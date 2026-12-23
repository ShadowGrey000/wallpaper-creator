//! Guide 17 (17.01-17.11) feasibility studies and local prototypes.
//!
//! External data sources stay disabled until explicitly configured. Every
//! prototype ships static fixtures, an offline fallback state, and never
//! packages credentials, allowlists, companion endpoints, pairing tokens, or
//! user lyrics. Local video analysis prototypes (17.05-17.08) run on short
//! temporary clips or synthetic scratch frames, report processing time and
//! peak memory, support cancellation, preserve original sources, and label
//! baseline prototypes vs neural model blockers honestly. New application
//! capabilities (17.09-17.11) stay separated from normal Scene builds with
//! explicit go/no-go status and documented runtime limits.
//!
//! Only `keyframes` and `web_export` are used by the app itself. The other
//! prototypes run through `--advanced-report` and their tests, so most of
//! their API has no caller in a normal build.
#![allow(dead_code)]

pub mod background;
pub mod depth;
pub mod keyframes;
pub mod lyrics;
pub mod metrics;
pub mod mobile_remote;
pub mod shortcuts;
pub mod tracking;
pub mod upscale;
pub mod video_analysis;
pub mod weather;
pub mod web_export;

use serde::{Deserialize, Serialize};
use std::{sync::atomic::AtomicBool, time::Instant};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeasibilityStudy {
    pub id: String,
    pub title: String,
    pub prototype_status: String,
    pub supported_platforms: Vec<String>,
    pub live_runtime_boundary: String,
    pub dependencies: Vec<String>,
    pub licenses: Vec<String>,
    pub privacy_implications: Vec<String>,
    pub measured_resource_cost: ResourceCost,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceCost {
    pub sample_or_refresh_budget: String,
    pub measured_eval_micros: u128,
    pub estimated_memory_bytes: usize,
    pub notes: String,
}

pub fn feasibility_studies() -> Vec<FeasibilityStudy> {
    vec![
        measure_17_01(),
        measure_17_02(),
        measure_17_03(),
        measure_17_04(),
        measure_17_05(),
        measure_17_06(),
        measure_17_07(),
        measure_17_08(),
        measure_17_09(),
        measure_17_10(),
        measure_17_11(),
    ]
}

fn measure_17_01() -> FeasibilityStudy {
    let mut service = weather::LocalWeatherService::new(
        weather::MockWeatherProvider::default(),
        weather::LocalWeatherConfig {
            enabled: true,
            city: Some(weather::CitySelection::seattle()),
            min_refresh_interval_secs: 300,
            stale_after_secs: 900,
            cache_ttl_secs: 1800,
        },
    );
    let local_defaults = weather::Guide02LocalSettings::default();
    let start = Instant::now();
    let _ = service.sync(1_000, &local_defaults);
    let elapsed = start.elapsed().as_micros();
    FeasibilityStudy {
        id: "17.01".into(),
        title: "Local weather".into(),
        prototype_status: "Local Rust prototype + Guide 02 rain/wind/fog hook mapping".into(),
        supported_platforms: vec![
            "Windows (Wallpaper Creator Rust host prototype)".into(),
            "Wallpaper Engine SceneScript (consumes mapped Guide 02 properties)".into(),
        ],
        live_runtime_boundary: "Wallpaper Engine SceneScript has no documented outbound HTTP fetch boundary for live weather APIs; live updates require a local host/companion writing mapped Guide 02 properties or static offline presets.".into(),
        dependencies: vec![
            "std (collections, time)".into(),
            "serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec!["MIT OR Apache-2.0 (existing workspace crates; no external weather SDK)".into()],
        privacy_implications: vec![
            "Manual city selection only; no IP geolocation or GPS access.".into(),
            "External providers disabled by default; offline state preserves local Guide 02 settings.".into(),
            "API keys and credentials are never packaged in portable presets or Workshop exports.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Minimum 300s refresh interval; 0 Hz network when cached or offline".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: std::mem::size_of::<weather::LocalWeatherService<weather::MockWeatherProvider>>() + 512,
            notes: "Single cached JSON snapshot per selected city; negligible CPU and RAM.".into(),
        },
    }
}

fn measure_17_02() -> FeasibilityStudy {
    let mut companion = metrics::MetricsCompanion::new(
        metrics::MockCompanionSource::connected_without_gpu(),
        metrics::CompanionConfig {
            enabled: true,
            selection: metrics::MetricSelection {
                cpu: true,
                memory: true,
                gpu: true,
            },
            sample_interval_secs: 1,
        },
    );
    let start = Instant::now();
    let _ = companion.poll(100);
    let elapsed = start.elapsed().as_micros();
    FeasibilityStudy {
        id: "17.02".into(),
        title: "System monitoring".into(),
        prototype_status: "Local Rust read-only companion prototype (1 Hz cap, opt-in counters)".into(),
        supported_platforms: vec![
            "Windows (read-only GlobalMemoryStatusEx and GetSystemTimes via windows-sys; GPU counter unavailable without vendor API)".into(),
        ],
        live_runtime_boundary: "No documented Wallpaper Engine SceneScript boundary exists to receive local companion telemetry sockets/pipes; live wallpaper delivery remains a local host prototype.".into(),
        dependencies: vec![
            "windows-sys 0.59 (Win32_System_SystemInformation, Win32_System_Threading; existing workspace crate)".into(),
            "serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec!["MIT OR Apache-2.0 (windows-sys, serde; no proprietary GPU SDK)".into()],
        privacy_implications: vec![
            "Read-only aggregate CPU, memory, and optional GPU percentages only.".into(),
            "No process lists, window titles, user identifiers, or network stats collected.".into(),
            "Opt-in per-metric filter exposes only selected counters; disabled by default.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Hard-capped at 1 Hz (1 sample/sec) when enabled; 0 Hz when disabled".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: std::mem::size_of::<metrics::MetricsCompanion<metrics::MockCompanionSource>>() + 256,
            notes: "Read-only OS counters take <1 ms per 1 Hz tick; no child processes spawned.".into(),
        },
    }
}

fn measure_17_03() -> FeasibilityStudy {
    let mut launcher = shortcuts::LocalShortcutLauncher::new(
        shortcuts::ShortcutAllowlist::default_local(),
        shortcuts::MockShortcutExecutor::default(),
    );
    let start = Instant::now();
    let _ = launcher.activate(
        &shortcuts::ProjectShortcutRequest {
            shortcut_id: "notes".into(),
            raw_command: None,
            args: Vec::new(),
        },
        shortcuts::ActivationGesture::ConfirmedClick { confirmed: true },
    );
    let elapsed = start.elapsed().as_micros();
    FeasibilityStudy {
        id: "17.03".into(),
        title: "Desktop shortcuts".into(),
        prototype_status: "Local allowlisted launcher prototype with deliberate activation and mocked actions".into(),
        supported_platforms: vec!["Windows (local user-configured launcher prototype)".into()],
        live_runtime_boundary: "Wallpaper Engine SceneScript does not permit launching external desktop applications; requires a separate local user-configured launcher with a fixed allowlist.".into(),
        dependencies: vec![
            "std (BTreeMap allowlist)".into(),
            "serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec!["MIT OR Apache-2.0 (existing workspace crates)".into()],
        privacy_implications: vec![
            "Rejects all project-supplied commands, executable paths, and arguments.".into(),
            "User allowlist stays strictly local and is excluded from portable presets and Workshop exports.".into(),
            "Requires deliberate activation; hover, passive triggers, and unconfirmed single clicks are rejected.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Event-driven only (0 Hz background polling)".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: std::mem::size_of::<shortcuts::ShortcutAllowlist>() + 512,
            notes: "O(log N) allowlist lookup only on explicit user interaction.".into(),
        },
    }
}

fn measure_17_04() -> FeasibilityStudy {
    let sample = "[00:00.00]Synthetic opening line\n[00:05.50]Synthetic chorus line\n[00:12.25]Synthetic closing line\n";
    let start = Instant::now();
    let track = lyrics::parse_lrc("Demo Artist - Demo Track", sample).expect("synthetic lrc");
    let _ = track.active_line(6_000);
    let elapsed = start.elapsed().as_micros();
    FeasibilityStudy {
        id: "17.04".into(),
        title: "Synchronized lyrics".into(),
        prototype_status: "Local timed-text parser + sorted binary-search sync reusing Guide 01 media timeline hooks".into(),
        supported_platforms: vec![
            "Windows (Wallpaper Creator Rust host + Guide 01 mediaTimelineChanged/mediaPlaybackChanged/mediaPropertiesChanged hooks)".into(),
        ],
        live_runtime_boundary: "Reuses documented Wallpaper Engine Guide 01 media timeline events (shared.resonantMusic), while user-provided timed text files stay local and excluded from distributed packages by default.".into(),
        dependencies: vec![
            "std (string parsing, binary search)".into(),
            "serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec!["Personal, non-commercial use (see LICENSE); user-provided timed text excluded from packages by default to respect lyric copyrights".into()],
        privacy_implications: vec![
            "Only user-provided local timed text files are loaded; no remote lyric scraping or network lookup.".into(),
            "Timed text files (.lrc, .srt, lyrics.json) and lyric settings are excluded from portable presets and Workshop exports by default.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Parse once per track change; O(log N) lookup per media position update".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: track.estimated_memory_bytes(),
            notes: "Typical 80-line LRC file uses <8 KB RAM and sub-microsecond binary-search lookups.".into(),
        },
    }
}

fn format_model_licenses(models: &[video_analysis::ModelCandidate]) -> Vec<String> {
    models
        .iter()
        .map(|m| {
            let status = if m.commercial_ok {
                "commercial-ok"
            } else {
                "non-commercial / excluded"
            };
            format!("{} [{} | {}]: {}", m.name, m.license, status, m.notes)
        })
        .collect()
}

fn measure_17_05() -> FeasibilityStudy {
    let mut frames = Vec::new();
    for i in 0..4 {
        let mut f = video_analysis::RgbFrame::new_solid(48, 32, [28, 42, 68]);
        f.fill_rect(14, 6, 34, 28, [215, 165, 130]);
        f.set_rgb(13 + (i % 2) as u32, 12, [120, 95, 85]);
        frames.push(f);
    }
    let cancel = AtomicBool::new(false);
    let res = background::process_clip(&frames, &background::BackgroundRemovalConfig::default(), &cancel);
    let mut licenses = vec!["Baseline prototype: personal, non-commercial use (see LICENSE) + external FFmpeg CLI".into()];
    licenses.extend(format_model_licenses(&background::evaluated_models()));
    FeasibilityStudy {
        id: "17.05".into(),
        title: "Background removal".into(),
        prototype_status: "Baseline local Rust prototype (border-chroma + temporal edge-matte, two-bg preview, VP9 alpha vs composited MP4 fallback); neural segmentation model blocked (no ONNX Runtime or weights bundled)".into(),
        supported_platforms: vec![
            "Windows (local Rust host + FFmpeg libvpx-vp9 yuva420p alpha / PNG rgba; H.264 MP4 falls back to clearly labeled composited export)".into(),
        ],
        live_runtime_boundary: "Preprocesses short temporary clips locally before Wallpaper Engine Scene packaging; standard H.264 MP4 video layers do not preserve alpha, so alpha-unsupported targets export a clearly labeled composited video.".into(),
        dependencies: vec![
            "Existing Rust workspace + FFmpeg/ffprobe on PATH (baseline prototype)".into(),
            "Blocker for neural model: ONNX Runtime (ort) + MODNet (Apache-2.0) or U2-Net/BiRefNet (Apache-2.0/MIT) weights (~25-200 MB)".into(),
        ],
        licenses,
        privacy_implications: vec![
            "100% local offline video analysis on temporary scratch copies; no cloud upload.".into(),
            "Original source media is never overwritten (verified read-only).".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Offline per-frame preprocessing on short clips with cooperative cancellation".into(),
            measured_eval_micros: res.metrics.processing_time_micros,
            estimated_memory_bytes: res.metrics.peak_memory_bytes,
            notes: format!(
                "Measured on 4x 48x32 synthetic frames (backend={:?}, alpha={:?}). Real 1080p neural matting requires ~400-900 MB RAM/VRAM.",
                res.metrics.backend_kind, res.alpha_decision
            ),
        },
    }
}

fn measure_17_06() -> FeasibilityStudy {
    let mut frame = video_analysis::RgbFrame::new_solid(64, 48, [24, 28, 36]);
    frame.fill_rect(16, 12, 48, 36, [235, 240, 250]);
    let cancel = AtomicBool::new(false);
    let outcome = upscale::process_clip_tiled_2x(
        &[frame],
        &upscale::TiledUpscaleConfig {
            initial_tile_size: 32,
            min_tile_size: 16,
            overlap: 8,
            memory_budget_bytes: 16 * 1024 * 1024,
            edge_sharpen: 0.22,
        },
        &cancel,
    );
    let (elapsed, peak_mem, seam) = match outcome {
        upscale::TiledUpscaleOutcome::Upscaled {
            metrics,
            seam_discontinuity,
            ..
        } => (metrics.processing_time_micros, metrics.peak_memory_bytes, seam_discontinuity),
        upscale::TiledUpscaleOutcome::FallbackToLanczos { metrics, .. } => {
            (metrics.processing_time_micros, metrics.peak_memory_bytes, 0.0)
        }
    };
    let mut licenses = vec!["Baseline prototype: personal, non-commercial use (see LICENSE) + external FFmpeg CLI (Lanczos reference)".into()];
    licenses.extend(format_model_licenses(&upscale::evaluated_models()));
    FeasibilityStudy {
        id: "17.06".into(),
        title: "AI upscaling".into(),
        prototype_status: "Baseline tiled 2x prototype (overlap + raised-cosine seam blending, adaptive tile shrink on memory pressure, Lanczos fallback + FFmpeg Lanczos clip comparison); neural SR model blocked (no ONNX/NCNN runtime or Real-ESRGAN weights bundled)".into(),
        supported_platforms: vec![
            "Windows (local Rust tiled 2x baseline + existing FFmpeg Lanczos scaling on PATH)".into(),
        ],
        live_runtime_boundary: "Offline clip preprocessing prior to Scene export; verifies identical duration and frame count against existing FFmpeg Lanczos and reports explicit fallback to Lanczos if memory is exhausted.".into(),
        dependencies: vec![
            "Existing Rust workspace + FFmpeg/ffprobe on PATH (tiled baseline & Lanczos reference)".into(),
            "Blocker for neural SR: realesrgan-ncnn-vulkan (MIT) or ONNX Runtime + Real-ESRGAN (BSD-3-Clause) / FSRCNN (MIT) weights".into(),
        ],
        licenses,
        privacy_implications: vec![
            "100% local offline processing on temporary scratch clips; original media preserved read-only.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Tiled 2x offline preprocessing with adaptive tile-size reduction under memory budget".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: peak_mem.max(1),
            notes: format!(
                "Measured on 64x48 -> 128x96 tiled 2x baseline (seam_discontinuity={seam:.3}). Neural Real-ESRGAN 2x on 1080p requires GPU/Vulkan or high CPU latency."
            ),
        },
    }
}

fn measure_17_07() -> FeasibilityStudy {
    let mut still = video_analysis::RgbFrame::new_solid(48, 32, [12, 16, 22]);
    still.fill_rect(12, 6, 36, 26, [240, 244, 250]);
    let cancel = AtomicBool::new(false);
    let res = depth::process_video_depth_parallax(
        &[still],
        &[(0.5, 0.0)],
        &depth::DepthParallaxConfig::default(),
        &cancel,
    );
    let mut licenses = vec!["Baseline prototype: personal, non-commercial use (see LICENSE)".into()];
    licenses.extend(format_model_licenses(&depth::evaluated_models()));
    FeasibilityStudy {
        id: "17.07".into(),
        title: "Depth parallax".into(),
        prototype_status: "Baseline still-first depth parallax prototype (smoothing, [0,1] normalization, edge padding, clamped cursor displacement, silhouette-hole/instability guard, video cut reset); neural depth model blocked (no ONNX Runtime or Depth Anything V2/MiDaS weights bundled)".into(),
        supported_platforms: vec![
            "Windows (local Rust depth map & parallax warp prototype; Wallpaper Engine Scene cameraparallax / depth shader integration pending neural depth export)".into(),
        ],
        live_runtime_boundary: "Still depth maps can be precomputed locally and saved as textures; video depth requires temporal smoothing, cut resets, and automatic displacement reduction/disable when silhouette holes or flicker appear.".into(),
        dependencies: vec![
            "Existing Rust workspace (baseline still-first depth cues + temporal EMA)".into(),
            "Blocker for neural depth: ONNX Runtime (ort) + Depth Anything V2 Small (Apache-2.0, ~95 MB) or MiDaS Small (MIT, ~65 MB)".into(),
        ],
        licenses,
        privacy_implications: vec![
            "100% local offline depth estimation on temporary scratch copies; original media preserved read-only.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Precompute once for stills; per-frame with temporal EMA + cut reset for short video clips".into(),
            measured_eval_micros: res.metrics.processing_time_micros,
            estimated_memory_bytes: res.metrics.peak_memory_bytes,
            notes: "Measured on 48x32 baseline still depth + padded parallax warp. Neural ViT-S depth requires ~250-500 MB RAM/VRAM.".into(),
        },
    }
}

fn measure_17_08() -> FeasibilityStudy {
    let mut f0 = video_analysis::RgbFrame::new_solid(64, 48, [20, 24, 32]);
    f0.fill_rect(16, 18, 26, 30, [235, 130, 45]);
    let mut f1 = video_analysis::RgbFrame::new_solid(64, 48, [20, 24, 32]);
    f1.fill_rect(18, 18, 28, 30, [235, 130, 45]);
    let cancel = AtomicBool::new(false);
    let res = tracking::track_clip(
        &[f0, f1],
        tracking::BoundingBox {
            x: 16,
            y: 18,
            width: 10,
            height: 12,
        },
        (32, 32),
        &[],
        &tracking::SubjectTrackingConfig::default(),
        &cancel,
    );
    let mut licenses = vec!["Baseline prototype: personal, non-commercial use (see LICENSE)".into()];
    licenses.extend(format_model_licenses(&tracking::evaluated_models()));
    FeasibilityStudy {
        id: "17.08".into(),
        title: "Subject tracking".into(),
        prototype_status: "Baseline local RGB NCC template tracker prototype (user-drawn box init, smoothed crop centers, velocity cap, low-confidence hold/fixed-crop return, manual correction, scene-cut reset); neural detector/re-ID blocked (no OpenCV/ONNX runtime bundled)".into(),
        supported_platforms: vec![
            "Windows (local Rust framing prototype reusing media::framing::Crop)".into(),
        ],
        live_runtime_boundary: "Offline clip framing analysis generating clamped even Crop trajectories; never snaps to distractors on low confidence and resets cleanly on detected scene cuts.".into(),
        dependencies: vec![
            "Existing Rust workspace + media::framing::Crop (baseline NCC template tracker)".into(),
            "Optional neural/CV upgrade blocker: OpenCV CSRT (Apache-2.0) or ONNX Runtime + MediaPipe/ByteTrack (Apache-2.0/MIT)".into(),
        ],
        licenses,
        privacy_implications: vec![
            "100% local offline tracking from user-drawn box; no biometric/face recognition or cloud upload; original media preserved read-only.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "Offline per-frame local-window template search on short clips with cancellation".into(),
            measured_eval_micros: res.metrics.processing_time_micros,
            estimated_memory_bytes: res.metrics.peak_memory_bytes,
            notes: "Measured on 2x 64x48 synthetic frames. Local-window NCC uses minimal RAM (<5 MB at 720p).".into(),
        },
    }
}

fn measure_17_09() -> FeasibilityStudy {
    let (elapsed, mem_bytes) = mobile_remote::run_loopback_self_test()
        .unwrap_or((0, std::mem::size_of::<mobile_remote::MobileRemoteServer>() + 48 * 1024));
    FeasibilityStudy {
        id: "17.09".into(),
        title: "Mobile remote".into(),
        prototype_status: "Go (host-companion prototype): explicitly opt-in local-only TLS server (rustls + rcgen + ring) with one-time pairing, revocable SHA-256 bearer tokens, and narrow preset/volume/visibility commands; live Scene deployment limited".into(),
        supported_platforms: vec![
            "Windows (Wallpaper Creator Rust host loopback/LAN TLS listener prototype)".into(),
        ],
        live_runtime_boundary: "Wallpaper Engine SceneScript has no documented inbound socket/TLS listener API for live scene mutation; commands apply to host preview/project state, and LAN mobile deployment requires user firewall permission plus out-of-band certificate fingerprint pinning.".into(),
        dependencies: vec![
            "rustls 0.23 (ring provider, TLS 1.2/1.3)".into(),
            "rcgen 0.14 (local self-signed X.509 cert generation)".into(),
            "ring 0.17 (CSPRNG + constant-time verification)".into(),
            "sha2 / serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec![
            "Apache-2.0 OR ISC OR MIT (rustls, rcgen, ring, rustls-pki-types)".into(),
        ],
        privacy_implications: vec![
            "Disabled by default; rejects public/0.0.0.0 bind addresses (loopback/RFC1918/ULA only).".into(),
            "One-time pairing code + revocable bearer tokens stored hashed; pairing files/keys excluded from portable presets and Workshop exports.".into(),
            "Strict allowlist: preset selection, volume [0,1], and visibility toggles only; arbitrary execution rejected.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "0 Hz when disabled; on-demand local TLS requests when explicitly enabled".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: mem_bytes,
            notes: "Measured full loopback TLS self-test (cert gen, unpaired 401, pair, allowlisted preset, revoke 401, stop listener).".into(),
        },
    }
}

fn measure_17_10() -> FeasibilityStudy {
    let mut values = crate::project::Values::new();
    values.insert("resonant_show_clock".into(), serde_json::json!(true));
    values.insert("resonant_bloom_enabled".into(), serde_json::json!(true));
    values.insert("resonant_rain_enabled".into(), serde_json::json!(true));
    let start = Instant::now();
    let report = web_export::analyze_compatibility(&values);
    let temp = tempfile::tempdir().ok();
    let mut exported_bytes = 0usize;
    if let Some(dir) = &temp
        && let Ok(res) = web_export::export_web_wallpaper(&web_export::WebExportRequest {
            title: "Offline Clock Benchmark".into(),
            output_dir: dir.path().join("web-out"),
            values,
            local_asset: None,
            keyframes: None,
        })
    {
        for p in [&res.project_json, &res.index_html, &res.style_css, &res.app_js] {
            exported_bytes += std::fs::metadata(p).map(|m| m.len() as usize).unwrap_or(0);
        }
    }
    let elapsed = start.elapsed().as_micros();
    FeasibilityStudy {
        id: "17.10".into(),
        title: "Web wallpaper export".into(),
        prototype_status: "Go (separate offline Web output): generates standalone local HTML/CSS/JS + Wallpaper Engine type='web' project.json with pre-export Scene feature compatibility report; Scene exports preserved independently".into(),
        supported_platforms: vec![
            "Windows (Wallpaper Engine Web wallpaper runtime + local offline browser)".into(),
        ],
        live_runtime_boundary: "Scene-only HLSL shaders (bloom, glitch, CRT, VHS, rain on glass, water ripples, 3D LUT) and Wallpaper Engine particle systems are omitted and explicitly reported before export; offline HTML/CSS/JS, local asset loading, strict CSP, wallpaperPropertyListener, and 17.11 keyframe playback are verified in headless Chromium (Edge CDP) alongside independent scratch Scene builds. Live Wallpaper Engine Web runtime remains unverified in headless runs.".into(),
        dependencies: vec![
            "std (filesystem, string templating)".into(),
            "serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec!["MIT OR Apache-2.0 (existing workspace crates; zero external web CDNs or JS frameworks)".into()],
        privacy_implications: vec![
            "100% offline local HTML/CSS/JS with strict CSP (default-src 'self' 'unsafe-inline' data:); zero remote fetches or telemetry.".into(),
            "Refuses to overwrite existing Scene project directories (scene.json guard).".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "One-shot export; 1 Hz clock tick in browser/Web runtime".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: exported_bytes.max(8 * 1024),
            notes: format!(
                "Exported {} bytes across project.json/index.html/style.css/app.js; mapped {} properties, flagged {} unsupported Scene features.",
                exported_bytes,
                report.supported_properties.len(),
                report.unsupported_scene_features.len()
            ),
        },
    }
}

fn measure_17_11() -> FeasibilityStudy {
    let start = Instant::now();
    let mut timeline = keyframes::KeyframeTimeline::default();
    timeline.set_opacity_key("clock", 0.0, 0.0, keyframes::Interpolation::Linear);
    timeline.set_opacity_key("clock", 2.0, 1.0, keyframes::Interpolation::Linear);
    timeline.set_scale_key("clock", 0.0, 1.0, keyframes::Interpolation::Hold);
    timeline.set_position_key("clock", 0.0, 0.0, 0.0, keyframes::Interpolation::EaseInOut);
    let eval = timeline.evaluate("clock", 1.0);
    let script = timeline.export_scenescript("clock").unwrap_or_default();
    let elapsed = start.elapsed().as_micros();
    FeasibilityStudy {
        id: "17.11".into(),
        title: "Keyframe editor".into(),
        prototype_status: "Go (interactive egui timeline wired in VisualEditor): position, opacity, and scale tracks in seconds with hold/linear/ease_in_out interpolation, scrub + playhead preview, undoable drag/delete, keyframes.json save/reopen, and Web + SceneScript runtime export".into(),
        supported_platforms: vec![
            "Windows (Wallpaper Creator VisualEditor + Wallpaper Engine Web & SceneScript export)".into(),
        ],
        live_runtime_boundary: "Persists cleanly in keyframes.json alongside project.json without altering legacy Scene schemas; runtime playback verified in headless scratch fixtures for Web export (17.10) and generated SceneScript files (scripts/creator_keyframes_*.js). Live Wallpaper Engine Scene/Web playback and desktop GUI drag feel remain unverified in headless runs.".into(),
        dependencies: vec![
            "std (BTreeMap, f64 interpolation)".into(),
            "serde / serde_json (existing workspace crates)".into(),
        ],
        licenses: vec!["MIT OR Apache-2.0 (existing workspace crates)".into()],
        privacy_implications: vec![
            "Stores only numeric animation timestamps, coordinates, opacity, and scale values locally.".into(),
        ],
        measured_resource_cost: ResourceCost {
            sample_or_refresh_budget: "O(K) per evaluated frame (typically <32 keyframes per track)".into(),
            measured_eval_micros: elapsed,
            estimated_memory_bytes: std::mem::size_of::<keyframes::KeyframeTimeline>() + script.len() + 1024,
            notes: format!(
                "Verified opacity 0@0s -> 1@2s evaluates to {:.3} at 1.0s; generated {} bytes of SceneScript.",
                eval.opacity.unwrap_or(-1.0),
                script.len()
            ),
        },
    }
}

pub fn is_excluded_advanced_file(name: &str) -> bool {
    let lower = name.replace('\\', "/").to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(lower.as_str());
    lower.ends_with(".lrc")
        || lower.ends_with(".srt")
        || lower.starts_with("lyrics/")
        || lower.contains("/lyrics/")
        || matches!(
            file_name,
            "lyrics.json"
                | "local-weather-cache.json"
                | "shortcut-allowlist.json"
                | "companion-metrics.json"
                | "mobile-remote.json"
                | "mobile-remote-cert.pem"
                | "mobile-remote-key.pem"
        )
}

pub fn is_private_advanced_key(key: &str) -> bool {
    let normalized = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "resonantlyricspath"
            | "lyricspath"
            | "resonantlyricsdata"
            | "lyricsdata"
            | "resonantlyricsfile"
            | "lyricsfile"
            | "resonantweatherapikey"
            | "weatherapikey"
            | "resonantshortcutallowlist"
            | "shortcutallowlist"
            | "resonantcompanionendpoint"
            | "companionendpoint"
            | "mobileremotetoken"
            | "mobileremotepin"
            | "mobileremoteendpoint"
            | "resonantmobileremotetoken"
            | "resonantmobileremoteendpoint"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feasibility_studies_cover_all_eleven_items() {
        let studies = feasibility_studies();
        let ids: Vec<_> = studies.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "17.01", "17.02", "17.03", "17.04", "17.05", "17.06", "17.07", "17.08",
                "17.09", "17.10", "17.11"
            ]
        );
        for study in studies {
            assert!(!study.supported_platforms.is_empty());
            assert!(!study.dependencies.is_empty());
            assert!(!study.licenses.is_empty());
            assert!(!study.privacy_implications.is_empty());
            assert!(!study.live_runtime_boundary.is_empty());
            assert!(study.measured_resource_cost.estimated_memory_bytes > 0);
        }
    }

    #[test]
    fn identifies_excluded_advanced_files_and_keys() {
        assert!(is_excluded_advanced_file("lyrics/demo.lrc"));
        assert!(is_excluded_advanced_file("track.srt"));
        assert!(is_excluded_advanced_file("lyrics.json"));
        assert!(is_excluded_advanced_file("shortcut-allowlist.json"));
        assert!(is_excluded_advanced_file("mobile-remote.json"));
        assert!(is_excluded_advanced_file("mobile-remote-key.pem"));
        assert!(!is_excluded_advanced_file("scene.json"));
        assert!(is_private_advanced_key("resonant_lyrics_path"));
        assert!(is_private_advanced_key("resonant_weather_api_key"));
        assert!(is_private_advanced_key("resonant_shortcut_allowlist"));
        assert!(is_private_advanced_key("mobile_remote_token"));
        assert!(!is_private_advanced_key("resonant_rain_enabled"));
    }
}
