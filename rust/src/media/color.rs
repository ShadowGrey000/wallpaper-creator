use super::*;

options!(Space {
    Source => "Same as source",
    Rec709 => "Rec. 709",
    Srgb => "sRGB",
    Ntsc => "Rec. 601 · NTSC",
    Pal => "Rec. 601 · PAL",
    P3 => "Display P3 · D65",
    Rec2020 => "Rec. 2020 · SDR"
});
options!(Levels { Auto => "Auto · source", Video => "Video · limited", Full => "Full" });
options!(Gamma {
    Auto => "Match output", Rec709 => "Rec. 709", Srgb => "sRGB",
    Rec2020 => "Rec. 2020 · 10-bit", Linear => "Linear", Pq => "ST 2084 · PQ", Hlg => "HLG"
});
options!(Dither { Off => "Off", Ordered => "Ordered", Random => "Random", Diffusion => "Error diffusion" });
options!(Tone { Mobius => "Mobius", Hable => "Hable", Reinhard => "Reinhard", Clip => "Clip" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Color {
    pub space: Space,
    pub levels: Levels,
    pub tag: Space,
    pub gamma: Gamma,
    pub dither: Dither,
    pub tone: Tone,
}

// FFmpeg and zscale use the same H.273 identifiers (primaries, transfer, matrix).
impl Space {
    fn codes(self) -> Option<(u8, u8, u8)> {
        Some(match self {
            Self::Source => return None,
            Self::Rec709 => (1, 1, 1),
            Self::Srgb => (1, 13, 1),
            Self::Ntsc => (6, 6, 6),
            Self::Pal => (5, 1, 5),
            Self::P3 => (12, 13, 1),
            Self::Rec2020 => (9, 14, 9),
        })
    }
}

impl Stream {
    pub fn hdr(&self) -> bool {
        matches!(self.color_transfer.as_str(), "smpte2084" | "arib-std-b67")
    }
    fn color_codes(&self) -> Result<(u8, u8, u8)> {
        let missing =
            if self.hdr() || self.color_space == "bt2020nc" || self.color_primaries == "bt2020" {
                9
            } else {
                1
            };
        let p = match self.color_primaries.as_str() {
            "" | "unknown" | "unspecified" => missing,
            "bt709" => 1,
            "bt470m" => 4,
            "bt470bg" => 5,
            "smpte170m" => 6,
            "smpte240m" => 7,
            "bt2020" => 9,
            "smpte431" => 11,
            "smpte432" => 12,
            other => bail!("Cannot convert {other} primaries. Choose Same as source."),
        };
        let t = match self.color_transfer.as_str() {
            "" | "unknown" | "unspecified" | "bt709" => 1,
            "bt470m" => 4,
            "bt470bg" => 5,
            "smpte170m" => 6,
            "smpte240m" => 7,
            "linear" => 8,
            "iec61966-2-1" => 13,
            "bt2020-10" => 14,
            "bt2020-12" => 15,
            "smpte2084" => 16,
            "arib-std-b67" => 18,
            other => bail!("Cannot convert {other} transfer. Choose Same as source."),
        };
        let m = match self.color_space.as_str() {
            "" | "unknown" | "unspecified" => missing,
            "bt709" => 1,
            "fcc" => 4,
            "bt470bg" => 5,
            "smpte170m" => 6,
            "smpte240m" => 7,
            "bt2020nc" => 9,
            "bt2020c" => 10,
            "gbr" | "rgb" => 0,
            other => bail!("Cannot convert {other} color matrix. Choose Same as source."),
        };
        Ok((p, t, m))
    }
    fn full(&self) -> bool {
        self.color_range == "pc" || self.pix_fmt.starts_with("yuvj") || self.color_space == "gbr"
    }
}

impl Color {
    pub fn active(&self) -> bool {
        self.space != Space::Source
            || self.levels != Levels::Auto
            || self.tag != Space::Source
            || self.gamma != Gamma::Auto
    }
    pub(super) fn validate(&self, source: &Stream) -> Result<()> {
        if self.space != Space::Source {
            source.color_codes()?;
        }
        Ok(())
    }
    fn full(&self, source: &Stream) -> bool {
        match self.levels {
            Levels::Auto => source.full(),
            Levels::Full => true,
            Levels::Video => false,
        }
    }

    pub(super) fn filters(&self, source: &Stream, ten_bit: bool, filters: &mut Vec<String>) {
        if let Some((p, t, m)) = self.space.codes() {
            // The input is checked during validation, before constructing a plan.
            let (pi, ti, mi) = source.color_codes().expect("validated color space");
            let rin = u8::from(source.full());
            let rout = u8::from(self.full(source));
            let dither = match self.dither {
                Dither::Off => 0,
                Dither::Ordered => 1,
                Dither::Random => 2,
                Dither::Diffusion => 3,
            };
            let input = format!("zscale=pin={pi}:tin={ti}:min={mi}:rin={rin}");
            let output = format!("p={p}:t={t}:m={m}:r={rout}:dither={dither}");
            if source.hdr() {
                let tone = match self.tone {
                    Tone::Mobius => "mobius",
                    Tone::Hable => "hable",
                    Tone::Reinhard => "reinhard",
                    Tone::Clip => "clip",
                };
                filters.push(format!("{input}:p={p}:t=linear:npl=100,format=gbrpf32le,tonemap=tonemap={tone}:desat=2,zscale={output}"));
            } else {
                filters.push(format!("{input}:{output}"));
            }
            filters.push(
                if ten_bit {
                    "format=yuv420p10le"
                } else {
                    "format=yuv420p"
                }
                .into(),
            );
        } else if self.levels != Levels::Auto {
            let from = if source.full() { "full" } else { "limited" };
            let to = if self.full(source) { "full" } else { "limited" };
            filters.push(format!("scale=in_range={from}:out_range={to}"));
        }
    }

    // Set metadata on the already converted frames. Output flags alone can be
    // overridden by filter negotiation or cause an unwanted matrix conversion.
    pub(super) fn metadata(&self, source: &Stream, filters: &mut Vec<String>) {
        let mut fields = Vec::new();
        if let Some((p, _, m)) = self.tag.codes().or(self.space.codes()) {
            fields.push(format!("color_primaries={p}:colorspace={m}"));
        }
        let gamma = match self.gamma {
            Gamma::Auto => self.space.codes().map(|(_, t, _)| t),
            Gamma::Rec709 => Some(1),
            Gamma::Srgb => Some(13),
            Gamma::Rec2020 => Some(14),
            Gamma::Linear => Some(8),
            Gamma::Pq => Some(16),
            Gamma::Hlg => Some(18),
        };
        if let Some(t) = gamma {
            fields.push(format!("color_trc={t}"));
        }
        if self.levels != Levels::Auto || self.space != Space::Source {
            fields.push(format!(
                "range={}",
                if self.full(source) { "pc" } else { "tv" }
            ));
        }
        if !fields.is_empty() {
            filters.push(format!("setparams={}", fields.join(":")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::delivery::{Entropy, Profile, Tune};
    use super::*;
    #[test]
    fn converts_pixels_and_writes_the_selected_tags() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let temp = tempfile::tempdir()?;
        let clip = temp.path().join("limited.mp4");
        let mut cmd = ffmpeg();
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=256x144:r=24:d=0.5",
            "-vf",
            "setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709",
            "-c:v",
            "libx264",
        ])
        .arg(&clip);
        run(cmd, &cancel, Some(Duration::from_secs(30)), |_| {})?;
        let source = probe(&clip, &cancel)?;
        let mut o = Encode::default();
        o.advanced.profile = Profile::High;
        o.advanced.level = "4.1".into();
        o.advanced.tune = Tune::Film;
        o.advanced.entropy = Entropy::Cabac;
        o.color.gamma = Gamma::Srgb;
        assert!(!o.automatic());
        for (i, space, levels, range, black) in [
            (0, Space::Source, Levels::Auto, "tv", 16u8),
            (1, Space::Source, Levels::Full, "pc", 0),
            (2, Space::Srgb, Levels::Full, "pc", 0),
            (3, Space::Rec709, Levels::Video, "tv", 16),
        ] {
            o.color.space = space;
            o.color.levels = levels;
            let file = temp.path().join(format!("case-{i}.mp4"));
            encode(&clip, &file, &source, &o, &cancel, &mut |_, _| {})?;
            let v = probe(&file, &cancel)?.video;
            assert_eq!(v.color_range, range);
            assert_eq!(v.profile, "High");
            assert_eq!(v.color_transfer, "iec61966-2-1");
            let mut raw = ffmpeg();
            raw.args(["-v", "error", "-i"]).arg(&file).args([
                "-frames:v",
                "1",
                "-vf",
                "extractplanes=y",
                "-f",
                "rawvideo",
                "-",
            ]);
            let frame = raw.output()?;
            assert!(frame.status.success());
            assert_eq!(frame.stdout.len(), 256 * 144);
            assert!(
                frame.stdout[0].abs_diff(black) <= 1,
                "case {i} luma {}",
                frame.stdout[0]
            );
        }
        Ok(())
    }

    #[test]
    fn thumbnail_color_paths_include_hdr_and_sdr() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let temp = tempfile::tempdir()?;
        let clip = temp.path().join("testsrc.mp4");
        let mut cmd = ffmpeg();
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x90:r=15:d=0.4",
            "-c:v",
            "libx264",
        ])
        .arg(&clip);
        run(cmd, &cancel, Some(Duration::from_secs(30)), |_| {})?;
        let mut source = probe(&clip, &cancel)?;
        let mut opts = Encode::default();
        opts.color.dither = Dither::Diffusion;
        opts.upscale = Some(1.5);
        opts.precise_scaling = true;
        for &space in Space::ITEMS {
            opts.color.space = space;
            let target = tempfile::tempdir()?;
            opts.thumbnail_plan(&source)?
                .render(&clip, target.path(), &cancel)?;
        }
        source.video.color_transfer = "smpte2084".into();
        opts.color.space = Space::Rec709;
        opts.thumbnail_plan(&source)?
            .render(&clip, temp.path(), &cancel)?;
        Ok(())
    }
}
