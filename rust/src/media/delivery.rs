use super::*;

options!(Profile { Auto => "Automatic", Baseline => "Baseline", Main => "Main", High => "High", Main10 => "Main 10" });
options!(Tune {
    Auto => "Automatic", Quality => "High quality", Ultra => "Ultra high quality",
    Low => "Low latency", Instant => "Ultra low latency", Film => "Film", Animation => "Animation",
    Grain => "Grain", Still => "Still image", FastDecode => "Fast decode", Zero => "Zero latency",
    Psnr => "PSNR", Ssim => "SSIM", Visual => "Visual quality"
});
options!(Entropy { Auto => "Automatic", Cabac => "CABAC", Cavlc => "CAVLC" });
options!(BReference { Auto => "Automatic", None => "Disabled", Middle => "Middle", Each => "Each" });
options!(AudioRate { Auto => "Source", Cd => "44.1 kHz", Studio => "48 kHz" });
options!(Channels { Auto => "Source", Mono => "Mono", Stereo => "Stereo" });

pub const LEVELS: &[&str] = &[
    "", "3.0", "3.1", "3.2", "4.0", "4.1", "4.2", "5.0", "5.1", "5.2", "6.0", "6.1", "6.2",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Advanced {
    pub profile: Profile,
    pub level: String,
    pub tune: Tune,
    pub entropy: Entropy,
    pub aq_strength: Option<u8>,
    pub temporal_aq: bool,
    pub fixed_gop: bool,
    pub disable_adaptive_b: bool,
    pub non_reference_p: bool,
    pub weighted_prediction: bool,
    pub strict_gop: bool,
    pub b_reference: BReference,
    pub aud: bool,
    pub high_tier: bool,
    pub force_encode: bool,
}

impl Encode {
    pub fn can_limit_rate(&self) -> bool {
        self.codec != Codec::Copy
            && !self.software_av1()
            && (self.rate == Rate::Bitrate
                || self.rate == Rate::Quality && matches!(self.device, Device::Cpu | Device::Nvenc))
    }
    pub fn min_peak(&self) -> u32 {
        if self.rate == Rate::Bitrate {
            self.bitrate.unwrap_or(6000)
        } else {
            100
        }
    }
    pub fn h264(&self) -> bool {
        self.codec.actual() == Codec::H264
    }
    pub fn supports_profile(&self, p: Profile) -> bool {
        match p {
            Profile::Auto => true,
            Profile::Main => !self.ten_bit && (self.h264() || self.codec == Codec::Hevc),
            Profile::Baseline => self.h264() && self.device != Device::Amf,
            Profile::High => self.h264(),
            Profile::Main10 => self.codec == Codec::Hevc && self.ten_bit,
        }
    }
    pub fn supports_tune(&self, t: Tune) -> bool {
        if t == Tune::Auto {
            return true;
        }
        match self.device {
            Device::Nvenc => {
                matches!(t, Tune::Quality | Tune::Low | Tune::Instant)
                    || t == Tune::Ultra && !self.h264()
            }
            Device::Cpu if self.codec == Codec::Av1 => matches!(t, Tune::Visual | Tune::Psnr),
            Device::Cpu => {
                matches!(
                    t,
                    Tune::Animation
                        | Tune::Grain
                        | Tune::Zero
                        | Tune::FastDecode
                        | Tune::Ssim
                        | Tune::Psnr
                ) || self.h264() && matches!(t, Tune::Film | Tune::Still)
            }
            _ => false,
        }
    }
    pub fn supports_entropy(&self) -> bool {
        self.h264() && self.device != Device::Qsv && self.advanced.profile != Profile::Baseline
    }
    pub fn supports_level(&self) -> bool {
        self.h264() && matches!(self.device, Device::Cpu | Device::Nvenc)
    }
    pub fn allows_b(&self) -> bool {
        self.codec != Codec::Av1
            && self.device != Device::Amf
            && self.advanced.profile != Profile::Baseline
            && !self.advanced.weighted_prediction
            && !matches!(self.advanced.tune, Tune::Zero | Tune::Instant)
    }
    pub fn allows_weighted(&self) -> bool {
        self.device == Device::Nvenc
            && self.codec != Codec::Av1
            && self.advanced.profile != Profile::Baseline
    }
    pub fn allows_tier(&self) -> bool {
        self.device == Device::Nvenc && matches!(self.codec, Codec::Hevc | Codec::Av1)
    }
    pub fn allows_aud(&self) -> bool {
        self.codec != Codec::Av1 && !(self.codec == Codec::Hevc && self.device == Device::Cpu)
    }
    pub fn has_lookahead(&self) -> bool {
        self.device == Device::Nvenc && self.lookahead.unwrap_or(0) > 0
    }

    // Reconcile dependent controls after a device/codec change or preset fallback.
    pub fn sync_encoder(&mut self) {
        if !self.supports_profile(self.advanced.profile) {
            self.advanced.profile = Profile::Auto;
        }
        if !self.supports_tune(self.advanced.tune) {
            self.advanced.tune = Tune::Auto;
        }
        if !self.supports_entropy() {
            self.advanced.entropy = Entropy::Auto;
        }
        if !self.supports_level() {
            self.advanced.level.clear();
        }
        if !self.allows_weighted() {
            self.advanced.weighted_prediction = false;
        }
        if !self.allows_tier() {
            self.advanced.high_tier = false;
        }
        if !self.allows_aud() {
            self.advanced.aud = false;
        }
        if !self.allows_b() {
            self.bframes = None;
        }
        if self.device != Device::Nvenc {
            self.advanced.temporal_aq = false;
            self.advanced.strict_gop = false;
            self.advanced.non_reference_p = false;
        }
        if self.device != Device::Nvenc || !self.spatial_aq {
            self.advanced.aq_strength = None;
        }
        if !self.has_lookahead() {
            self.advanced.fixed_gop = false;
        }
        if self.device != Device::Nvenc || !self.allows_b() || self.bframes == Some(0) {
            self.advanced.b_reference = BReference::Auto;
            self.advanced.disable_adaptive_b = false;
        }
        if !self.has_lookahead() {
            self.advanced.disable_adaptive_b = false;
        }
        if self.software_av1() && self.rate == Rate::Cbr {
            self.rate = Rate::Bitrate;
        }
    }

    pub(super) fn validate_delivery(&self) -> Result<()> {
        let a = &self.advanced;
        ensure!(
            self.codec != Codec::Copy || (!self.color.active() && a == &Advanced::default()),
            "Switch to Encode & adjust to change color or compression."
        );
        ensure!(
            self.audio != Audio::Copy
                || (self.channels == Channels::Auto && self.sample_rate == AudioRate::Auto),
            "Choose AAC to change the channel layout or sample rate."
        );
        ensure!(
            a.aq_strength.is_none_or(|v| (1..=15).contains(&v)),
            "Spatial AQ strength must be between 1 and 15."
        );
        ensure!(
            LEVELS.contains(&a.level.as_str()),
            "Unsupported H.264 level."
        );
        ensure!(
            self.supports_profile(a.profile),
            "Choose a profile compatible with this codec and bit depth."
        );
        ensure!(
            self.supports_tune(a.tune),
            "Choose tuning supported by this encoder."
        );
        let mut valid = self.clone();
        valid.sync_encoder();
        ensure!(
            valid.advanced == *a && valid.bframes == self.bframes,
            "Incompatible encoder settings. Check the profile, lookahead and B-frame options."
        );
        if self.device == Device::Cpu
            && self.rate == Rate::Quality
            && self.quality == Some(0)
            && self.peak.is_some()
        {
            bail!("Disable the peak bitrate limit at quality 0.");
        }
        if self.h264()
            && self.device == Device::Cpu
            && self.rate == Rate::Quality
            && self.quality == Some(0)
            && a.profile != Profile::Auto
        {
            bail!("Set the H.264 profile to Automatic for lossless CRF 0.");
        }
        Ok(())
    }

    pub(super) fn append_advanced(&self, cmd: &mut Command) {
        let a = &self.advanced;
        if a.profile != Profile::Auto {
            cmd.args([
                "-profile:v",
                match a.profile {
                    Profile::Baseline => "baseline",
                    Profile::Main => "main",
                    Profile::High => "high",
                    Profile::Main10 => "main10",
                    Profile::Auto => unreachable!(),
                },
            ]);
        }
        if !a.level.is_empty() {
            cmd.args(["-level:v", &a.level]);
        }
        if a.high_tier {
            cmd.args(["-tier", "1"]);
        }
        if a.tune != Tune::Auto {
            if self.software_av1() {
                cmd.args([
                    "-svtav1-params",
                    if a.tune == Tune::Visual {
                        "tune=0"
                    } else {
                        "tune=1"
                    },
                ]);
            } else {
                cmd.args([
                    "-tune",
                    match a.tune {
                        Tune::Quality => "hq",
                        Tune::Ultra => "uhq",
                        Tune::Low => "ll",
                        Tune::Instant => "ull",
                        Tune::Film => "film",
                        Tune::Animation => "animation",
                        Tune::Grain => "grain",
                        Tune::Still => "stillimage",
                        Tune::FastDecode => "fastdecode",
                        Tune::Zero => "zerolatency",
                        Tune::Psnr => "psnr",
                        Tune::Ssim => "ssim",
                        Tune::Auto | Tune::Visual => unreachable!(),
                    },
                ]);
            }
        }
        if a.entropy != Entropy::Auto {
            cmd.args([
                "-coder",
                if a.entropy == Entropy::Cabac {
                    "cabac"
                } else {
                    "cavlc"
                },
            ]);
        }
        if !self.allows_b() && self.codec != Codec::Av1 && self.device != Device::Amf {
            cmd.args(["-bf", "0"]);
        }
        if a.aud {
            cmd.args(["-aud", "1"]);
        }
        if self.device == Device::Nvenc {
            if let Some(strength) = a.aq_strength {
                cmd.args(["-aq-strength", &strength.to_string()]);
            }
            for (enabled, flag) in [
                (a.temporal_aq, "-temporal-aq"),
                (a.fixed_gop, "-no-scenecut"),
                (a.non_reference_p, "-nonref_p"),
                (a.strict_gop, "-strict_gop"),
                (a.weighted_prediction, "-weighted_pred"),
            ] {
                if enabled {
                    cmd.args([flag, "1"]);
                }
            }
            if self.has_lookahead() && self.allows_b() && self.bframes != Some(0) {
                cmd.args(["-b_adapt", if a.disable_adaptive_b { "0" } else { "1" }]);
            }
            if a.b_reference != BReference::Auto {
                cmd.args([
                    "-b_ref_mode",
                    match a.b_reference {
                        BReference::None => "disabled",
                        BReference::Middle => "middle",
                        BReference::Each => "each",
                        _ => unreachable!(),
                    },
                ]);
            }
        }
    }

    pub fn estimate_mb(&self, source: &Source) -> Option<f64> {
        if let Some(target) = self.target_size_mb {
            return performance::target_plan(self, source, target, None).ok()?.0.estimate_mb(source)
                .map(|estimate| estimate / performance::PAYLOAD_FRACTION);
        }
        if self.codec == Codec::Copy || self.rate == Rate::Quality {
            return None;
        }
        let audio = if self.audio == Audio::Mute || source.audio.is_empty() {
            0
        } else if self.audio == Audio::Copy {
            return None;
        } else {
            self.audio_bitrate.unwrap_or(192)
        };
        Some(
            (f64::from(self.bitrate.unwrap_or(6000)) + f64::from(audio))
                * match LoopPlan::new(self, source).ok()? {
                    Some(plan) => plan.duration(),
                    None => self.clip_length(source)?,
                }
                / 8000.0,
        )
    }
}
