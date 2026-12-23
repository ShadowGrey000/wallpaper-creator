//! 17.02 System monitoring prototype.
//!
//! Optional read-only local companion for CPU, GPU, and memory counters.
//! Samples at most once per second (1 Hz), exposes only explicitly selected
//! values, keeps CPU/memory independent when GPU data is unavailable, and
//! keeps the wallpaper usable when the companion disconnects.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct MetricSelection {
    pub cpu: bool,
    pub memory: bool,
    pub gpu: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct RawMetricsSample {
    pub cpu_percent: Option<f32>,
    pub memory_used_percent: Option<f32>,
    pub memory_used_mb: Option<u64>,
    pub memory_total_mb: Option<u64>,
    pub gpu_percent: Option<f32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum MetricReading {
    Disabled,
    Unavailable,
    Available(f32),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum CompanionConnection {
    Disabled,
    Connected,
    Disconnected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CompanionConfig {
    /// Disabled by default until explicitly opted into by the user.
    pub enabled: bool,
    pub selection: MetricSelection,
    pub sample_interval_secs: u64,
}

impl Default for CompanionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            selection: MetricSelection::default(),
            sample_interval_secs: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExposedMetrics {
    pub connection: CompanionConnection,
    pub sampled_at_secs: Option<u64>,
    pub cpu: MetricReading,
    pub memory: MetricReading,
    pub gpu: MetricReading,
    pub wallpaper_usable: bool,
}

pub trait MetricsSource {
    fn is_connected(&self) -> bool;
    fn sample_read_only(&mut self) -> Option<RawMetricsSample>;
}

#[derive(Debug, Clone)]
pub struct MockCompanionSource {
    pub connected: bool,
    pub sample: RawMetricsSample,
    pub sample_count: u32,
}

impl MockCompanionSource {
    pub fn connected_without_gpu() -> Self {
        Self {
            connected: true,
            sample: RawMetricsSample {
                cpu_percent: Some(24.5),
                memory_used_percent: Some(58.0),
                memory_used_mb: Some(9_280),
                memory_total_mb: Some(16_000),
                gpu_percent: None,
            },
            sample_count: 0,
        }
    }

    pub fn disconnect(&mut self) {
        self.connected = false;
    }
}

impl MetricsSource for MockCompanionSource {
    fn is_connected(&self) -> bool {
        self.connected
    }

    fn sample_read_only(&mut self) -> Option<RawMetricsSample> {
        if !self.connected {
            return None;
        }
        self.sample_count += 1;
        Some(self.sample)
    }
}

/// Read-only local Windows host sampler using `GlobalMemoryStatusEx` and
/// `GetSystemTimes`. GPU usage is reported as unavailable (`None`) because no
/// vendor-neutral, zero-dependency read-only GPU API is assumed.
#[derive(Debug, Default)]
pub struct LocalHostMetricsSource {
    #[cfg(windows)]
    prev_times: Option<(u64, u64, u64)>,
}

impl LocalHostMetricsSource {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(windows)]
fn filetime_u64(ft: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

impl MetricsSource for LocalHostMetricsSource {
    fn is_connected(&self) -> bool {
        true
    }

    fn sample_read_only(&mut self) -> Option<RawMetricsSample> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::FILETIME;
            use windows_sys::Win32::System::SystemInformation::{
                GlobalMemoryStatusEx, MEMORYSTATUSEX,
            };
            use windows_sys::Win32::System::Threading::GetSystemTimes;

            let (memory_used_percent, memory_used_mb, memory_total_mb) = unsafe {
                let mut status: MEMORYSTATUSEX = std::mem::zeroed();
                status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
                if GlobalMemoryStatusEx(&mut status) != 0 && status.ullTotalPhys > 0 {
                    let total_mb = status.ullTotalPhys / (1024 * 1024);
                    let used_bytes = status.ullTotalPhys.saturating_sub(status.ullAvailPhys);
                    let used_mb = used_bytes / (1024 * 1024);
                    let pct = (used_bytes as f64 / status.ullTotalPhys as f64 * 100.0) as f32;
                    (Some(pct.clamp(0.0, 100.0)), Some(used_mb), Some(total_mb))
                } else {
                    (None, None, None)
                }
            };

            let cpu_percent = unsafe {
                let mut idle = FILETIME {
                    dwLowDateTime: 0,
                    dwHighDateTime: 0,
                };
                let mut kernel = idle;
                let mut user = idle;
                if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                    let cur = (filetime_u64(idle), filetime_u64(kernel), filetime_u64(user));
                    let result = if let Some((p_idle, p_kernel, p_user)) = self.prev_times {
                        let d_idle = cur.0.saturating_sub(p_idle);
                        let d_kernel = cur.1.saturating_sub(p_kernel);
                        let d_user = cur.2.saturating_sub(p_user);
                        let total = d_kernel.saturating_add(d_user);
                        if total > 0 {
                            let busy = total.saturating_sub(d_idle);
                            Some(((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32)
                        } else {
                            Some(0.0)
                        }
                    } else {
                        Some(0.0)
                    };
                    self.prev_times = Some(cur);
                    result
                } else {
                    None
                }
            };

            Some(RawMetricsSample {
                cpu_percent,
                memory_used_percent,
                memory_used_mb,
                memory_total_mb,
                gpu_percent: None,
            })
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

pub struct MetricsCompanion<S: MetricsSource> {
    pub source: S,
    pub config: CompanionConfig,
    last_sample_secs: Option<u64>,
    last_exposed: Option<ExposedMetrics>,
}

impl<S: MetricsSource> MetricsCompanion<S> {
    pub fn new(source: S, config: CompanionConfig) -> Self {
        Self {
            source,
            config,
            last_sample_secs: None,
            last_exposed: None,
        }
    }

    pub fn poll(&mut self, now_secs: u64) -> ExposedMetrics {
        if !self.config.enabled {
            return ExposedMetrics {
                connection: CompanionConnection::Disabled,
                sampled_at_secs: None,
                cpu: MetricReading::Disabled,
                memory: MetricReading::Disabled,
                gpu: MetricReading::Disabled,
                wallpaper_usable: true,
            };
        }

        let interval = self.config.sample_interval_secs.max(1);
        if self.source.is_connected()
            && let (Some(last_at), Some(cached)) = (self.last_sample_secs, &self.last_exposed)
            && now_secs.saturating_sub(last_at) < interval
            && cached.connection == CompanionConnection::Connected
        {
            return cached.clone();
        }

        let exposed = if !self.source.is_connected() {
            self.disconnected_snapshot()
        } else if let Some(raw) = self.source.sample_read_only() {
            self.last_sample_secs = Some(now_secs);
            ExposedMetrics {
                connection: CompanionConnection::Connected,
                sampled_at_secs: Some(now_secs),
                cpu: project(self.config.selection.cpu, raw.cpu_percent),
                memory: project(self.config.selection.memory, raw.memory_used_percent),
                gpu: project(self.config.selection.gpu, raw.gpu_percent),
                wallpaper_usable: true,
            }
        } else {
            self.disconnected_snapshot()
        };

        self.last_exposed = Some(exposed.clone());
        exposed
    }

    fn disconnected_snapshot(&self) -> ExposedMetrics {
        ExposedMetrics {
            connection: CompanionConnection::Disconnected,
            sampled_at_secs: self.last_sample_secs,
            cpu: if self.config.selection.cpu {
                MetricReading::Unavailable
            } else {
                MetricReading::Disabled
            },
            memory: if self.config.selection.memory {
                MetricReading::Unavailable
            } else {
                MetricReading::Disabled
            },
            gpu: if self.config.selection.gpu {
                MetricReading::Unavailable
            } else {
                MetricReading::Disabled
            },
            wallpaper_usable: true,
        }
    }
}

fn project(selected: bool, value: Option<f32>) -> MetricReading {
    if !selected {
        MetricReading::Disabled
    } else if let Some(v) = value {
        MetricReading::Available(v.clamp(0.0, 100.0))
    } else {
        MetricReading::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_one_hz_cap_selection_filter_independent_cpu_and_disconnect_safety() {
        let mut companion = MetricsCompanion::new(
            MockCompanionSource::connected_without_gpu(),
            CompanionConfig {
                enabled: true,
                selection: MetricSelection {
                    cpu: true,
                    memory: false,
                    gpu: true,
                },
                sample_interval_secs: 1,
            },
        );

        let first = companion.poll(100);
        assert_eq!(first.connection, CompanionConnection::Connected);
        assert_eq!(first.cpu, MetricReading::Available(24.5));
        assert_eq!(first.memory, MetricReading::Disabled);
        assert_eq!(first.gpu, MetricReading::Unavailable);
        assert!(first.wallpaper_usable);
        assert_eq!(companion.source.sample_count, 1);

        // Polling again within the same second returns cached value without resampling.
        let throttled = companion.poll(100);
        assert_eq!(throttled, first);
        assert_eq!(companion.source.sample_count, 1);

        // Next second samples again.
        let second = companion.poll(101);
        assert_eq!(second.sampled_at_secs, Some(101));
        assert_eq!(companion.source.sample_count, 2);

        // Disconnect companion: selected metrics become Unavailable, wallpaper stays usable.
        companion.source.disconnect();
        let disconnected = companion.poll(102);
        assert_eq!(disconnected.connection, CompanionConnection::Disconnected);
        assert_eq!(disconnected.cpu, MetricReading::Unavailable);
        assert_eq!(disconnected.memory, MetricReading::Disabled);
        assert_eq!(disconnected.gpu, MetricReading::Unavailable);
        assert!(disconnected.wallpaper_usable);
    }

    #[test]
    fn local_windows_host_sampler_reads_memory_and_reports_gpu_unavailable() {
        let mut source = LocalHostMetricsSource::new();
        let sample = source.sample_read_only();
        #[cfg(windows)]
        {
            let sample = sample.expect("Windows host sample");
            assert!(sample.memory_total_mb.is_some_and(|mb| mb > 0));
            assert!(sample.memory_used_percent.is_some());
            assert!(sample.cpu_percent.is_some());
            assert_eq!(sample.gpu_percent, None);
        }
    }
}
