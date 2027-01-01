use super::*;
use media::{color::*, delivery::*};

pub(super) fn quality(ui: &mut Ui, o: &mut Encode, source: &Source) {
    ui.separator();
    section(ui, "Quality & size");
    optional_f64(ui, "target-size", "Target MP4 size (MB)", &mut o.target_size_mb, 100.0,
        0.001..=media::MAX_TEXTURE as f64 / 1e6);
    if let Some(target) = o.target_size_mb {
        match media::performance::target_plan(o, source, target, None) {
            Ok((resolved, bytes)) => muted(ui, format!(
                "{} kbps variable bitrate · {:.3} MB maximum · 3% overhead reserve",
                resolved.bitrate.unwrap(), bytes as f64 / 1e6)),
            Err(error) => { ui.colored_label(pal().danger, error.to_string()); }
        }
    } else {
        let sw = o.software_av1();
        select(ui, "rate", "Rate control", &mut o.rate, |v| {
            v != Rate::Cbr || !sw
        });
        if o.rate == Rate::Quality {
            let q = o.default_quality();
            let delta = if o.codec == Codec::Av1 && o.device == Device::Amf {
                20
            } else {
                4
            };
            ui.horizontal_wrapped(|ui| {
                for (label, level) in [
                    ("Auto", None),
                    ("Compact", Some(q + 2 * delta)),
                    ("Good", Some(q + delta)),
                    ("High", Some(q)),
                    ("Best", Some(q - 2 * delta)),
                ] {
                    ui.selectable_value(&mut o.quality, level, label);
                }
            });
            let name = o.device.quality_name();
            let mut current = o.quality.unwrap_or(q);
            labeled(ui, &format!("Quality ({name})"), |ui| {
                if ui
                    .add(egui::Slider::new(&mut current, o.quality_range()))
                    .changed()
                {
                    o.quality = Some(current);
                }
            });
            muted(
                ui,
                if o.device == Device::Nvenc {
                    "Quality-based VBR. Lower CQ values preserve more detail."
                } else {
                    "Lower values preserve more detail and usually produce larger files."
                },
            );
        } else {
            optional_u32(
                ui,
                "bitrate",
                "Video bitrate (kbps)",
                &mut o.bitrate,
                6000,
                100..=150000,
            );
        }
        if o.can_limit_rate() {
            let min = o.min_peak().clamp(100, 150000);
            optional_u32(
                ui,
                "peak",
                "Peak bitrate (kbps)",
                &mut o.peak,
                if o.rate == Rate::Quality { 20000 } else { min },
                min..=150000,
            );
        }
        if o.rate == Rate::Cbr || o.can_limit_rate() && o.peak.is_some() {
            let peak = if o.rate == Rate::Cbr {
                o.bitrate
            } else {
                o.peak
            };
            optional_u32(
                ui,
                "buffer",
                "Buffer size (kbits)",
                &mut o.buffer,
                peak.unwrap_or(6000).saturating_mul(2),
                100..=300000,
            );
        }
    }
    if o.device != Device::Nvenc || o.nv_preset.is_empty() {
        select(ui, "speed", "Encoding speed", &mut o.speed, |s| {
            o.device != Device::Amf || s != media::Speed::VerySlow
        });
    }
    if o.device == Device::Nvenc {
        labeled(ui, "NVENC preset", |ui| {
            let names = [
                ("", "Match encoding speed"),
                ("p1", "P1 · fastest"),
                ("p2", "P2 · faster"),
                ("p3", "P3 · fast"),
                ("p4", "P4 · balanced"),
                ("p5", "P5 · slow"),
                ("p6", "P6 · slower"),
                ("p7", "P7 · highest quality"),
            ];
            let label = names
                .iter()
                .find(|(k, _)| *k == o.nv_preset)
                .map_or("Automatic", |x| x.1);
            ComboBox::from_id_salt("nv-preset")
                .width(ui.available_width().clamp(140., 260.))
                .wrap_mode(egui::TextWrapMode::Truncate)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (id, name) in names {
                        ui.selectable_value(&mut o.nv_preset, id.into(), name);
                    }
                });
        });
    }
}

pub(super) fn encoder(ui: &mut Ui, o: &mut Encode) {
    section(ui, "Encoding profile");
    if o.codec == Codec::Av1 {
        labeled(ui, "AV1 profile", |ui| {
            ui.label(t("Main"));
        });
    } else {
        let mut profile = o.advanced.profile;
        select(ui, "profile", "Profile", &mut profile, |p| {
            o.supports_profile(p)
        });
        o.advanced.profile = profile;
        if o.codec == Codec::Hevc {
            muted(
                ui,
                "Change bit depth in Video to switch between Main and Main 10.",
            );
        }
    }
    if o.supports_level() {
        labeled(ui, "H.264 level", |ui| {
            let level = &mut o.advanced.level;
            ComboBox::from_id_salt("level")
                .width(ui.available_width().clamp(140., 260.))
                .wrap_mode(egui::TextWrapMode::Truncate)
                .selected_text(if level.is_empty() {
                    "Automatic"
                } else {
                    level.as_str()
                })
                .show_ui(ui, |ui| {
                    for &v in LEVELS {
                        ui.selectable_value(
                            level,
                            v.to_string(),
                            if v.is_empty() { "Automatic" } else { v },
                        );
                    }
                });
        });
    }
    if o.allows_tier() {
        ui.checkbox(&mut o.advanced.high_tier, t("High tier"));
    }
    if matches!(o.device, Device::Cpu | Device::Nvenc) {
        let mut tune = o.advanced.tune;
        select(ui, "tune", "Tuning", &mut tune, |t| o.supports_tune(t));
        o.advanced.tune = tune;
    }
    if o.supports_entropy() {
        select(
            ui,
            "entropy",
            "Entropy coding",
            &mut o.advanced.entropy,
            |_| true,
        );
    }
    if o.device == Device::Nvenc {
        select(ui, "multi", "Multipass", &mut o.multipass, |_| true);
    }
    ui.separator();
    section(ui, "Frame structure");
    optional_u32(ui, "gop", "Keyframe interval", &mut o.gop, 60, 1..=100000);
    if o.allows_weighted() {
        ui.checkbox(&mut o.advanced.weighted_prediction, t("Weighted prediction"))
            .on_hover_text(tip("Disables B-frames on NVENC."));
    }
    o.sync_encoder();
    if o.allows_b() {
        let mut reorder = o.bframes != Some(0);
        if ui.checkbox(&mut reorder, t("Frame reordering")).changed() {
            o.bframes = if reorder { None } else { Some(0) };
        }
        if reorder {
            let max = o.bframe_limit();
            optional_u32(
                ui,
                "bframes",
                "Maximum B-frames",
                &mut o.bframes,
                2,
                1..=max,
            );
            if o.device == Device::Nvenc {
                select(
                    ui,
                    "bref",
                    "B-frame references",
                    &mut o.advanced.b_reference,
                    |_| true,
                );
            }
        }
    } else if o.codec != Codec::Av1 && o.device != Device::Amf {
        muted(ui, "The current profile or tuning disables B-frames.");
    }
    if o.allows_aud() {
        ui.checkbox(&mut o.advanced.aud, t("Insert access unit delimiters"));
    }
    if o.device == Device::Nvenc {
        ui.checkbox(
            &mut o.advanced.non_reference_p,
            t("Allow non-reference P-frames"),
        );
        ui.checkbox(
            &mut o.advanced.strict_gop,
            t("Minimize bitrate variation between keyframe groups"),
        );
        ui.separator();
        section(ui, "NVENC analysis");
        optional_u32(
            ui,
            "lookahead",
            "Lookahead (frames)",
            &mut o.lookahead,
            20,
            1..=32,
        );
        if o.has_lookahead() {
            ui.checkbox(
                &mut o.advanced.fixed_gop,
                t("Disable adaptive I-frames at scene cuts"),
            );
            if o.allows_b() && o.bframes != Some(0) {
                let mut adapt = !o.advanced.disable_adaptive_b;
                if ui.checkbox(&mut adapt, t("Adaptive B-frames")).changed() {
                    o.advanced.disable_adaptive_b = !adapt;
                }
            }
        }
        ui.checkbox(&mut o.spatial_aq, t("Spatial adaptive quantization"));
        if o.spatial_aq {
            let mut strength = o.advanced.aq_strength.unwrap_or(8);
            labeled(ui, "AQ strength", |ui| {
                if ui.add(egui::Slider::new(&mut strength, 1..=15)).changed() {
                    o.advanced.aq_strength = Some(strength);
                }
            });
        }
        ui.checkbox(
            &mut o.advanced.temporal_aq,
            t("Temporal adaptive quantization"),
        );
    }
    o.sync_encoder();
    ui.separator();
    section(ui, "MP4 packaging");
    if o.codec == Codec::Auto {
        let mut bypass = !o.advanced.force_encode;
        if ui
            .checkbox(&mut bypass, t("Bypass re-encoding when compatible"))
            .changed()
        {
            o.advanced.force_encode = !bypass;
        }
        muted(
            ui,
            "Automatic only reuses an unchanged H.264 MP4 with default settings.",
        );
    }
    if ui.button(t("Reset advanced settings")).clicked() {
        o.advanced = Default::default();
        o.bframes = None;
        o.gop = None;
        o.lookahead = None;
        o.spatial_aq = false;
        o.multipass = Default::default();
        o.standard_mp4 = false;
    }
}

pub(super) fn package(ui: &mut Ui, o: &mut Encode) {
    let mut fast = !o.standard_mp4;
    if ui.checkbox(&mut fast,t("Network optimization")).on_hover_text(tip("Place the index at the start of newly packaged MP4 files for faster loading. Existing MP4s reused unchanged keep their original layout.")).changed(){o.standard_mp4=!fast;}
}

pub(super) fn color(ui: &mut Ui, o: &mut Encode, source: &Source) {
    section(ui, "Color management");
    let v = &source.video;
    let known = |text: &str| {
        if text.is_empty() || text == "unknown" {
            "untagged".to_string()
        } else {
            text.to_string()
        }
    };
    if v.color_primaries.is_empty() && v.color_transfer.is_empty() && v.color_space.is_empty() {
        muted(ui, "The source has no color space tags.");
    } else {
        muted(
            ui,
            format!(
                "Source   {}  /  {}  /  {}  /  {}",
                known(&v.color_primaries),
                known(&v.color_transfer),
                known(&v.color_space),
                known(&v.color_range)
            ),
        );
    }
    let c = &mut o.color;
    select(
        ui,
        "color-space",
        "Output color space",
        &mut c.space,
        |_| true,
    );
    select(ui, "range", "Data levels", &mut c.levels, |_| true);
    if c.space != Space::Source {
        select(ui, "dither", "Dithering", &mut c.dither, |_| true);
        if v.hdr() {
            select(ui, "tone", "HDR to SDR", &mut c.tone, |_| true);
            muted(ui, "Converts HDR to SDR with a 100-nit reference white.");
        } else if v.color_primaries.is_empty()
            || v.color_transfer.is_empty()
            || v.color_space.is_empty()
        {
            muted(
                ui,
                "Conversion assumes Rec. 709 for missing SDR color information.",
            );
        }
    }
    muted(
        ui,
        "Output space and data levels convert the video pixels. Auto keeps the source range.",
    );
    ui.separator();
    section(ui, "Playback metadata");
    labeled(ui, "Color space tag", |ui| {
        let name = |s: Space| {
            if s == Space::Source {
                "Match output"
            } else {
                s.label()
            }
        };
        ComboBox::from_id_salt("color-tag")
            .width(ui.available_width().clamp(140., 260.))
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(c.tag))
            .show_ui(ui, |ui| {
                for &v in Space::ITEMS {
                    ui.selectable_value(&mut c.tag, v, name(v));
                }
            });
    });
    select(ui, "gamma-tag", "Gamma tag", &mut c.gamma, |_| true);
    muted(
        ui,
        "Overrides only change how players interpret the output. Use Match output unless you need to correct a tag.",
    );
    if matches!(c.gamma, Gamma::Hlg | Gamma::Pq) && (!v.hdr() || c.space != Space::Source) {
        ui.colored_label(
            pal().danger,
            t("An HDR tag on SDR pixels can cause incorrect brightness."),
        );
    }
    if ui.button(t("Reset color management")).clicked() {
        *c = Color::default();
    }
    ui.separator();
    section(ui, "Image adjustments");
    let p = &mut o.picture;
    ui.add(egui::Slider::new(&mut p.brightness, -100..=100).text("Brightness"));
    ui.add(egui::Slider::new(&mut p.contrast, -100..=100).text("Contrast"));
    ui.add(egui::Slider::new(&mut p.saturation, -100..=100).text("Saturation"));
    if ui.button(t("Reset adjustments")).clicked() {
        p.brightness = 0;
        p.contrast = 0;
        p.saturation = 0;
    }
}

pub(super) fn audio(ui: &mut Ui, setup: &mut Setup, layer: bool) {
    section(ui, "Audio output");
    if setup.source.audio.is_empty() {
        muted(ui, "The video has no audio.");
        return;
    }
    let o = &mut setup.options;
    let looping = o.looping.mode != media::looping::LoopMode::Off;
    let can_copy = !looping && !o.retimed();
    select(ui, "audio", "Output", &mut o.audio, |mode| {
        can_copy || mode != Audio::Copy
    });
    if o.audio != Audio::Mute {
        labeled(ui, "Source track", |ui| {
            let selected = setup
                .source
                .audio
                .iter()
                .find(|track| o.audio_index == Some(track.index));
            ComboBox::from_id_salt("track")
                .width(ui.available_width().min(260.))
                .wrap_mode(egui::TextWrapMode::Truncate)
                .selected_text(
                    selected.map_or_else(|| "Default track".into(), |track| track.audio_label()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut o.audio_index, None, t("Default track"));
                    for track in &setup.source.audio {
                        ui.selectable_value(
                            &mut o.audio_index,
                            Some(track.index),
                            track.audio_label(),
                        );
                    }
                });
        });
        if o.audio != Audio::Copy {
            optional_u32(
                ui,
                "audio-bitrate",
                "AAC bitrate (kbps)",
                &mut o.audio_bitrate,
                192,
                48..=320,
            );
            select(ui, "sample-rate", "Sample rate", &mut o.sample_rate, |_| {
                true
            });
            select(ui, "channels", "Channels", &mut o.channels, |_| true);
        }
    }
    if layer {
        muted(
            ui,
            "The scene uses a separate stereo sound layer. Mute here removes that layer. For reversible mute and volume, open Wallpaper settings.",
        );
    }
}
