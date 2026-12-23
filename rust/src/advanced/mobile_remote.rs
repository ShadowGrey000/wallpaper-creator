//! 17.09 Mobile remote prototype.
//!
//! Explicitly opt-in, local-only companion endpoint over TLS (`rustls` +
//! `rcgen` + `ring`) with one-time pairing codes, SHA-256-hashed revocable
//! bearer tokens, and a narrow command allowlist restricted to selected
//! presets, volume, and visibility toggles. No arbitrary execution.

use anyhow::{Context, Result, anyhow, bail, ensure};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error as TlsError, ServerConfig,
    ServerConnection, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MAX_REQUEST_BYTES: usize = 8 * 1024;
const MAX_PAIRED_DEVICES: usize = 16;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityTarget {
    Clock,
    Date,
    Quote,
    Weather,
    MusicPanel,
    Particles,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RemoteCommand {
    SelectPreset { preset_id: String },
    SetVolume { volume: f32 },
    SetVisibility { target: VisibilityTarget, visible: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemoteState {
    pub active_preset: String,
    pub allowed_presets: Vec<String>,
    pub volume: f32,
    pub visibility: BTreeMap<VisibilityTarget, bool>,
}

impl RemoteState {
    pub fn new(allowed_presets: Vec<String>) -> Self {
        let active_preset = allowed_presets.first().cloned().unwrap_or_default();
        let mut visibility = BTreeMap::new();
        visibility.insert(VisibilityTarget::Clock, true);
        visibility.insert(VisibilityTarget::Date, true);
        visibility.insert(VisibilityTarget::Quote, false);
        visibility.insert(VisibilityTarget::Weather, false);
        visibility.insert(VisibilityTarget::MusicPanel, false);
        visibility.insert(VisibilityTarget::Particles, true);
        Self {
            active_preset,
            allowed_presets,
            volume: 0.75,
            visibility,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MobileRemoteConfig {
    /// Disabled by default until explicitly enabled by the user.
    pub enabled: bool,
    /// Must be loopback or RFC1918/ULA local-network address.
    pub bind_addr: String,
    /// Explicit allowlist of preset IDs selectable by paired remotes.
    pub allowed_presets: Vec<String>,
}

impl Default for MobileRemoteConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_addr: "127.0.0.1:0".into(),
            allowed_presets: Vec::new(),
        }
    }
}

pub fn is_local_only_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            let seg0 = v6.segments()[0];
            // Unique local (fc00::/7) or link-local (fe80::/10)
            (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PairRequest {
    pairing_code: String,
    device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairResponse {
    pub device_id: String,
    pub token: String,
    pub cert_sha256: String,
}

#[derive(Debug, Clone)]
struct PendingPairing {
    code_hash: [u8; 32],
    expires_at: Instant,
}

#[derive(Debug, Clone)]
struct PairedDevice {
    device_id: String,
    device_name: String,
    token_hash: [u8; 32],
}

#[derive(Debug)]
struct SharedController {
    state: RemoteState,
    pending_pairing: Option<PendingPairing>,
    devices: BTreeMap<String, PairedDevice>,
    cert_sha256: String,
    rng: SystemRandom,
}

impl SharedController {
    fn new(allowed_presets: Vec<String>, cert_sha256: String) -> Self {
        Self {
            state: RemoteState::new(allowed_presets),
            pending_pairing: None,
            devices: BTreeMap::new(),
            cert_sha256,
            rng: SystemRandom::new(),
        }
    }

    fn random_hex(&self, bytes_len: usize) -> Result<String> {
        let mut buf = vec![0u8; bytes_len];
        self.rng
            .fill(&mut buf)
            .map_err(|_| anyhow!("OS CSPRNG failed"))?;
        Ok(hex_encode(&buf))
    }

    fn begin_pairing(&mut self, ttl: Duration) -> Result<String> {
        let code = self.random_hex(4)?.to_ascii_uppercase();
        self.pending_pairing = Some(PendingPairing {
            code_hash: sha256_bytes(code.as_bytes()),
            expires_at: Instant::now() + ttl,
        });
        Ok(code)
    }

    fn complete_pairing(&mut self, req: PairRequest) -> Result<PairResponse, (u16, String)> {
        let pending = self
            .pending_pairing
            .as_ref()
            .ok_or((403, "Pairing is not active.".into()))?;
        if Instant::now() > pending.expires_at {
            self.pending_pairing = None;
            return Err((403, "Pairing code expired.".into()));
        }
        let provided_hash = sha256_bytes(req.pairing_code.trim().as_bytes());
        if !ct_eq(&pending.code_hash, &provided_hash) {
            return Err((401, "Invalid pairing code.".into()));
        }
        let device_name = req.device_name.trim();
        if device_name.is_empty() || device_name.len() > 64 {
            return Err((400, "Device name must be 1-64 characters.".into()));
        }
        if self.devices.len() >= MAX_PAIRED_DEVICES {
            return Err((403, "Maximum paired devices reached.".into()));
        }
        // Consume one-time pairing code on success.
        self.pending_pairing = None;
        let device_id = format!(
            "dev-{}",
            self.random_hex(6)
                .map_err(|e| (500, format!("Token generation failed: {e}")))?
        );
        let token = self
            .random_hex(32)
            .map_err(|e| (500, format!("Token generation failed: {e}")))?;
        let token_hash = sha256_bytes(token.as_bytes());
        self.devices.insert(
            device_id.clone(),
            PairedDevice {
                device_id: device_id.clone(),
                device_name: device_name.to_owned(),
                token_hash,
            },
        );
        Ok(PairResponse {
            device_id,
            token,
            cert_sha256: self.cert_sha256.clone(),
        })
    }

    fn authenticate(&self, bearer_token: Option<&str>) -> bool {
        let Some(token) = bearer_token.filter(|t| !t.is_empty()) else {
            return false;
        };
        let hash = sha256_bytes(token.as_bytes());
        let mut matched = false;
        for dev in self.devices.values() {
            if ct_eq(&dev.token_hash, &hash) {
                matched = true;
            }
        }
        matched
    }

    fn revoke_device(&mut self, device_id: &str) -> bool {
        self.devices.remove(device_id).is_some()
    }

    fn apply_command(&mut self, cmd: RemoteCommand) -> Result<RemoteState, (u16, String)> {
        match cmd {
            RemoteCommand::SelectPreset { preset_id } => {
                if !self.state.allowed_presets.iter().any(|p| p == &preset_id) {
                    return Err((
                        400,
                        format!("Preset '{preset_id}' is not in the remote allowlist."),
                    ));
                }
                self.state.active_preset = preset_id;
            }
            RemoteCommand::SetVolume { volume } => {
                if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
                    return Err((400, "Volume must be between 0.0 and 1.0.".into()));
                }
                self.state.volume = volume;
            }
            RemoteCommand::SetVisibility { target, visible } => {
                self.state.visibility.insert(target, visible);
            }
        }
        Ok(self.state.clone())
    }
}

pub struct MobileRemoteServer {
    addr: SocketAddr,
    cert_sha256: String,
    running: Arc<AtomicBool>,
    controller: Arc<Mutex<SharedController>>,
    handle: Option<JoinHandle<()>>,
}

impl MobileRemoteServer {
    /// Starts the local-only TLS companion server ONLY when `config.enabled` is true.
    pub fn start(config: &MobileRemoteConfig) -> Result<Self> {
        ensure!(
            config.enabled,
            "Mobile remote is disabled by default and must be explicitly enabled."
        );
        let parsed: SocketAddr = config
            .bind_addr
            .parse()
            .with_context(|| format!("Invalid bind address: {}", config.bind_addr))?;
        ensure!(
            is_local_only_ip(parsed.ip()),
            "Mobile remote only permits loopback or local-network addresses (got {}).",
            parsed.ip()
        );

        let mut sans = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
        let ip_str = parsed.ip().to_string();
        if !sans.contains(&ip_str) {
            sans.push(ip_str);
        }
        let certified = rcgen::generate_simple_self_signed(sans)
            .context("Failed to generate local TLS certificate via rcgen")?;
        let cert_der = certified.cert.der().to_vec();
        let cert_sha256 = hex_encode(&sha256_bytes(&cert_der));
        let key_der = PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into());

        // This link never leaves the local network, so ring without post-quantum
        // key exchange is fine.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls_config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context("Failed to configure TLS protocol versions")?
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(cert_der)], key_der)
            .context("Failed to configure rustls server certificate")?;
        let tls_config = Arc::new(tls_config);

        let listener = TcpListener::bind(parsed)
            .with_context(|| format!("Failed to bind local TLS listener on {parsed}"))?;
        let addr = listener.local_addr()?;
        listener
            .set_nonblocking(true)
            .context("Failed to set listener non-blocking")?;

        let running = Arc::new(AtomicBool::new(true));
        let controller = Arc::new(Mutex::new(SharedController::new(
            config.allowed_presets.clone(),
            cert_sha256.clone(),
        )));

        let run_flag = Arc::clone(&running);
        let ctrl_ref = Arc::clone(&controller);
        let handle = thread::spawn(move || {
            while run_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let _ = handle_tls_connection(stream, &tls_config, &ctrl_ref);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            cert_sha256,
            running,
            controller,
            handle: Some(handle),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn cert_sha256(&self) -> &str {
        &self.cert_sha256
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn begin_pairing(&self, ttl: Duration) -> Result<String> {
        self.controller
            .lock()
            .map_err(|_| anyhow!("Controller lock poisoned"))?
            .begin_pairing(ttl)
    }

    pub fn revoke_device(&self, device_id: &str) -> Result<bool> {
        Ok(self
            .controller
            .lock()
            .map_err(|_| anyhow!("Controller lock poisoned"))?
            .revoke_device(device_id))
    }

    pub fn paired_device_names(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .controller
            .lock()
            .map_err(|_| anyhow!("Controller lock poisoned"))?
            .devices
            .values()
            .map(|d| (d.device_id.clone(), d.device_name.clone()))
            .collect())
    }

    pub fn state(&self) -> Result<RemoteState> {
        Ok(self
            .controller
            .lock()
            .map_err(|_| anyhow!("Controller lock poisoned"))?
            .state
            .clone())
    }

    /// Disables the feature and immediately stops the TLS listener.
    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MobileRemoteServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_tls_connection(
    stream: TcpStream,
    tls_config: &Arc<ServerConfig>,
    controller: &Arc<Mutex<SharedController>>,
) -> Result<()> {
    let conn = ServerConnection::new(Arc::clone(tls_config))?;
    let mut tls = StreamOwned::new(conn, stream);

    let (method, path, auth, body) = match read_http_request(&mut tls) {
        Ok(req) => req,
        Err((status, msg)) => {
            let _ = write_json_response(&mut tls, status, &serde_json::json!({ "error": msg }));
            return Ok(());
        }
    };

    let (status, payload) = dispatch_request(&method, &path, auth.as_deref(), &body, controller);
    let _ = write_json_response(&mut tls, status, &payload);
    Ok(())
}

fn dispatch_request(
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: &[u8],
    controller: &Arc<Mutex<SharedController>>,
) -> (u16, serde_json::Value) {
    let Ok(mut ctrl) = controller.lock() else {
        return (500, serde_json::json!({ "error": "Controller unavailable." }));
    };

    match (method, path) {
        ("POST", "/pair") => match serde_json::from_slice::<PairRequest>(body) {
            Ok(req) => match ctrl.complete_pairing(req) {
                Ok(resp) => (200, serde_json::to_value(resp).unwrap_or_default()),
                Err((code, msg)) => (code, serde_json::json!({ "error": msg })),
            },
            Err(e) => (400, serde_json::json!({ "error": format!("Invalid pair request: {e}") })),
        },
        ("GET", "/status") => {
            if !ctrl.authenticate(bearer) {
                return (401, serde_json::json!({ "error": "Unpaired or revoked device." }));
            }
            (200, serde_json::to_value(&ctrl.state).unwrap_or_default())
        }
        ("POST", "/command") => {
            if !ctrl.authenticate(bearer) {
                return (401, serde_json::json!({ "error": "Unpaired or revoked device." }));
            }
            match serde_json::from_slice::<RemoteCommand>(body) {
                Ok(cmd) => match ctrl.apply_command(cmd) {
                    Ok(state) => (200, serde_json::to_value(state).unwrap_or_default()),
                    Err((code, msg)) => (code, serde_json::json!({ "error": msg })),
                },
                Err(e) => (
                    400,
                    serde_json::json!({ "error": format!("Rejected command: {e}") }),
                ),
            }
        }
        _ => (404, serde_json::json!({ "error": "Endpoint not found." })),
    }
}

fn read_http_request<R: Read>(
    reader: &mut R,
) -> Result<(String, String, Option<String>, Vec<u8>), (u16, String)> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let mut header_end = None;
    let mut content_length = 0usize;

    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|e| (400, format!("Read error: {e}")))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQUEST_BYTES {
            return Err((413, "Request exceeds 8 KiB limit.".into()));
        }
        if header_end.is_none()
            && let Some(pos) = find_subsequence(&buf, b"\r\n\r\n")
        {
            header_end = Some(pos + 4);
            let header_str = std::str::from_utf8(&buf[..pos])
                .map_err(|_| (400, "Non-UTF8 HTTP headers.".into()))?;
            for line in header_str.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_length = v
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| (400, "Invalid Content-Length.".into()))?;
                    if content_length > MAX_REQUEST_BYTES {
                        return Err((413, "Request body exceeds 8 KiB limit.".into()));
                    }
                }
            }
        }
        if let Some(end) = header_end
            && buf.len() >= end + content_length
        {
            break;
        }
    }

    let end = header_end.ok_or((400, "Incomplete HTTP request.".into()))?;
    let header_str =
        std::str::from_utf8(&buf[..end - 4]).map_err(|_| (400, "Invalid HTTP headers.".into()))?;
    let mut lines = header_str.lines();
    let request_line = lines
        .next()
        .ok_or((400, "Missing HTTP request line.".into()))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or((400, "Missing HTTP method.".into()))?
        .to_owned();
    let path = parts
        .next()
        .ok_or((400, "Missing HTTP path.".into()))?
        .to_owned();

    let mut bearer = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("authorization")
            && let Some(tok) = v.trim().strip_prefix("Bearer ")
        {
            bearer = Some(tok.trim().to_owned());
        }
    }

    let body_end = (end + content_length).min(buf.len());
    Ok((method, path, bearer, buf[end..body_end].to_vec()))
}

fn write_json_response<W: Write>(
    writer: &mut W,
    status: u16,
    value: &serde_json::Value,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let body = serde_json::to_vec(value)?;
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    writer.write_all(header.as_bytes())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let out = hasher.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Pinned-certificate TLS client for loopback/LAN pairing verification.
#[derive(Debug)]
struct PinnedCertVerifier {
    expected_sha256: String,
    algs: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let actual = hex_encode(&sha256_bytes(end_entity.as_ref()));
        if ct_eq(actual.as_bytes(), self.expected_sha256.as_bytes()) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

pub struct PinnedTlsClient {
    addr: SocketAddr,
    tls_config: Arc<ClientConfig>,
}

impl PinnedTlsClient {
    pub fn new(addr: SocketAddr, expected_cert_sha256: &str) -> Result<Self> {
        // This link never leaves the local network, so ring without post-quantum
        // key exchange is fine.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = Arc::new(PinnedCertVerifier {
            expected_sha256: expected_cert_sha256.to_owned(),
            algs: provider.signature_verification_algorithms,
        });
        let tls_config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context("Failed to configure TLS client versions")?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        Ok(Self {
            addr,
            tls_config: Arc::new(tls_config),
        })
    }

    pub fn request(
        &self,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: Option<&serde_json::Value>,
    ) -> Result<(u16, serde_json::Value)> {
        let stream = TcpStream::connect_timeout(&self.addr, Duration::from_secs(2))?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let server_name = ServerName::try_from("localhost".to_owned())?;
        let conn = ClientConnection::new(Arc::clone(&self.tls_config), server_name)?;
        let mut tls = StreamOwned::new(conn, stream);

        let body_bytes = match body {
            Some(v) => serde_json::to_vec(v)?,
            None => Vec::new(),
        };
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            body_bytes.len()
        );
        if let Some(tok) = bearer {
            req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
        }
        req.push_str("\r\n");
        tls.write_all(req.as_bytes())?;
        if !body_bytes.is_empty() {
            tls.write_all(&body_bytes)?;
        }
        tls.flush()?;

        let mut raw = Vec::new();
        let _ = tls.read_to_end(&mut raw);
        let split = find_subsequence(&raw, b"\r\n\r\n")
            .ok_or_else(|| anyhow!("Malformed HTTP response from mobile remote"))?;
        let header_str = std::str::from_utf8(&raw[..split])?;
        let status: u16 = header_str
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| anyhow!("Missing HTTP status code"))?;
        let json_body: serde_json::Value = serde_json::from_slice(&raw[split + 4..])?;
        Ok((status, json_body))
    }
}

/// Runs a self-contained loopback TLS verification cycle and returns elapsed micros.
pub fn run_loopback_self_test() -> Result<(u128, usize)> {
    let start = Instant::now();
    let cfg = MobileRemoteConfig {
        enabled: true,
        bind_addr: "127.0.0.1:0".into(),
        allowed_presets: vec!["midnight-focus".into(), "zen-timer".into()],
    };
    let mut server = MobileRemoteServer::start(&cfg)?;
    let client = PinnedTlsClient::new(server.addr(), server.cert_sha256())?;

    // Unpaired device rejected.
    let (status, _) = client.request(
        "POST",
        "/command",
        None,
        Some(&serde_json::json!({ "action": "set_volume", "volume": 0.2 })),
    )?;
    ensure!(status == 401, "Expected 401 for unpaired request, got {status}");

    // Pair over TLS and apply narrow command.
    let code = server.begin_pairing(Duration::from_secs(60))?;
    let (pair_status, pair_json) = client.request(
        "POST",
        "/pair",
        None,
        Some(&serde_json::json!({ "pairing_code": code, "device_name": "SelfTestPhone" })),
    )?;
    ensure!(pair_status == 200, "Expected 200 on pair, got {pair_status}");
    let paired: PairResponse = serde_json::from_value(pair_json)?;

    let (cmd_status, _) = client.request(
        "POST",
        "/command",
        Some(&paired.token),
        Some(&serde_json::json!({ "action": "select_preset", "preset_id": "zen-timer" })),
    )?;
    ensure!(cmd_status == 200, "Expected 200 on allowlisted preset, got {cmd_status}");
    ensure!(server.state()?.active_preset == "zen-timer");

    // Revoke and confirm rejection.
    ensure!(server.revoke_device(&paired.device_id)?);
    let (revoked_status, _) = client.request(
        "POST",
        "/command",
        Some(&paired.token),
        Some(&serde_json::json!({ "action": "set_volume", "volume": 0.1 })),
    )?;
    ensure!(revoked_status == 401, "Expected 401 after revocation");

    let addr = server.addr();
    server.stop();
    if TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
        bail!("Listener stayed open after disabling mobile remote");
    }
    Ok((
        start.elapsed().as_micros(),
        std::mem::size_of::<MobileRemoteServer>() + 48 * 1024,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_and_rejects_public_bind_addresses() {
        let default_cfg = MobileRemoteConfig::default();
        assert!(!default_cfg.enabled);
        assert!(MobileRemoteServer::start(&default_cfg).is_err());

        let public_cfg = MobileRemoteConfig {
            enabled: true,
            bind_addr: "0.0.0.0:0".into(),
            allowed_presets: vec!["midnight".into()],
        };
        assert!(MobileRemoteServer::start(&public_cfg).is_err());
        assert!(is_local_only_ip("127.0.0.1".parse().unwrap()));
        assert!(is_local_only_ip("192.168.1.20".parse().unwrap()));
        assert!(!is_local_only_ip("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn unpaired_rejected_narrow_commands_work_revocation_and_disable_stop_listener() -> Result<()> {
        let cfg = MobileRemoteConfig {
            enabled: true,
            bind_addr: "127.0.0.1:0".into(),
            allowed_presets: vec!["minimal-clock".into(), "nocturne".into()],
        };
        let mut server = MobileRemoteServer::start(&cfg)?;
        let addr = server.addr();
        let client = PinnedTlsClient::new(addr, server.cert_sha256())?;

        // 1. Unpaired device cannot read status or change settings.
        let (st, _) = client.request("GET", "/status", None, None)?;
        assert_eq!(st, 401);
        let (st, _) = client.request(
            "POST",
            "/command",
            Some("forged-token"),
            Some(&serde_json::json!({ "action": "set_volume", "volume": 0.1 })),
        )?;
        assert_eq!(st, 401);
        assert!((server.state()?.volume - 0.75).abs() < 1e-6);

        // 2. Wrong cert fingerprint is rejected by TLS client.
        let bad_pin = PinnedTlsClient::new(addr, &"00".repeat(32))?;
        assert!(bad_pin.request("GET", "/status", None, None).is_err());

        // 3. Pair device over TLS with one-time code.
        let code = server.begin_pairing(Duration::from_secs(60))?;
        let (st, body) = client.request(
            "POST",
            "/pair",
            None,
            Some(&serde_json::json!({ "pairing_code": code, "device_name": "Pixel 9" })),
        )?;
        assert_eq!(st, 200);
        let paired: PairResponse = serde_json::from_value(body)?;
        assert_eq!(server.paired_device_names()?.len(), 1);

        // Reusing the one-time pairing code fails.
        let (reuse_st, _) = client.request(
            "POST",
            "/pair",
            None,
            Some(&serde_json::json!({ "pairing_code": code, "device_name": "Rogue" })),
        )?;
        assert_eq!(reuse_st, 403);

        // 4. Narrow commands succeed: preset, volume, visibility.
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({ "action": "select_preset", "preset_id": "nocturne" })),
        )?;
        assert_eq!(st, 200);
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({ "action": "set_volume", "volume": 0.35 })),
        )?;
        assert_eq!(st, 200);
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({
                "action": "set_visibility",
                "target": "quote",
                "visible": true
            })),
        )?;
        assert_eq!(st, 200);

        let state = server.state()?;
        assert_eq!(state.active_preset, "nocturne");
        assert!((state.volume - 0.35).abs() < 1e-6);
        assert_eq!(state.visibility.get(&VisibilityTarget::Quote), Some(&true));

        // 5. Reject arbitrary execution, unknown commands, out-of-range volume, and non-allowlisted presets.
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({ "action": "exec", "cmd": "calc.exe" })),
        )?;
        assert_eq!(st, 400);
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({ "action": "select_preset", "preset_id": "../../etc/passwd" })),
        )?;
        assert_eq!(st, 400);
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({ "action": "set_volume", "volume": 2.5 })),
        )?;
        assert_eq!(st, 400);

        // 6. Revocation immediately ends access.
        assert!(server.revoke_device(&paired.device_id)?);
        let (st, _) = client.request(
            "POST",
            "/command",
            Some(&paired.token),
            Some(&serde_json::json!({ "action": "set_volume", "volume": 0.9 })),
        )?;
        assert_eq!(st, 401);
        assert!((server.state()?.volume - 0.35).abs() < 1e-6);

        // 7. Disabling the feature stops the listener.
        server.stop();
        assert!(!server.is_running());
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
        Ok(())
    }

    #[test]
    fn expired_and_invalid_pairing_codes_rejected_and_paired_status_succeeds() -> Result<()> {
        let cfg = MobileRemoteConfig {
            enabled: true,
            bind_addr: "127.0.0.1:0".into(),
            allowed_presets: vec!["minimal-clock".into(), "zen".into()],
        };
        let mut server = MobileRemoteServer::start(&cfg)?;
        let client = PinnedTlsClient::new(server.addr(), server.cert_sha256())?;

        // Expired pairing code is rejected (403).
        let expired_code = server.begin_pairing(Duration::ZERO)?;
        thread::sleep(Duration::from_millis(10));
        let (st, _) = client.request(
            "POST",
            "/pair",
            None,
            Some(&serde_json::json!({ "pairing_code": expired_code, "device_name": "Phone" })),
        )?;
        assert_eq!(st, 403);

        // Wrong pairing code returns 401 and empty device name returns 400 without consuming valid code.
        let code = server.begin_pairing(Duration::from_secs(60))?;
        let (st, _) = client.request(
            "POST",
            "/pair",
            None,
            Some(&serde_json::json!({ "pairing_code": "WRONG999", "device_name": "Phone" })),
        )?;
        assert_eq!(st, 401);
        let (st, _) = client.request(
            "POST",
            "/pair",
            None,
            Some(&serde_json::json!({ "pairing_code": code, "device_name": "   " })),
        )?;
        assert_eq!(st, 400);

        // Valid pairing succeeds and authenticated GET /status returns current RemoteState.
        let (st, body) = client.request(
            "POST",
            "/pair",
            None,
            Some(&serde_json::json!({ "pairing_code": code, "device_name": "Local Tablet" })),
        )?;
        assert_eq!(st, 200);
        let paired: PairResponse = serde_json::from_value(body)?;

        let (st, status_body) = client.request("GET", "/status", Some(&paired.token), None)?;
        assert_eq!(st, 200);
        let remote_state: RemoteState = serde_json::from_value(status_body)?;
        assert_eq!(remote_state.active_preset, "minimal-clock");
        assert_eq!(remote_state.allowed_presets, vec!["minimal-clock", "zen"]);

        server.stop();
        Ok(())
    }
}
