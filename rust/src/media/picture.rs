use super::*;

options!(Scaler {
    Bicubic => "Bicubic · balanced",
    Lanczos => "Lanczos · crisp",
    Spline => "Spline · smooth",
    Bilinear => "Bilinear · fast",
    Area => "Area · downscale",
    Nearest => "Nearest · pixel art"
});
options!(Sharpen { Adaptive => "Contrast adaptive", Unsharp => "Unsharp mask" });

impl Scaler {
    fn flag(self) -> &'static str {
        match self {
            Self::Bicubic => "bicubic",
            Self::Lanczos => "lanczos",
            Self::Spline => "spline",
            Self::Bilinear => "bilinear",
            Self::Area => "area",
            Self::Nearest => "neighbor",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Picture {
    pub sharpen: u8,
    pub detail: i16,
    pub method: Sharpen,
    pub denoise: u8,
    pub deband: u8,
    pub deinterlace: bool,
    pub brightness: i16,
    pub contrast: i16,
    pub saturation: i16,
}

impl Picture {
    pub fn active(&self) -> bool {
        self.detail != 0
            || self.sharpen != 0
            || self.denoise != 0
            || self.deband != 0
            || self.deinterlace
            || self.brightness != 0
            || self.contrast != 0
            || self.saturation != 0
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            (-100..=100).contains(&self.detail)
                && self.sharpen <= 100
                && self.denoise <= 100
                && self.deband <= 100
                && (-100..=100).contains(&self.brightness)
                && (-100..=100).contains(&self.contrast)
                && (-100..=100).contains(&self.saturation),
            "Picture adjustment is outside its supported range."
        );
        Ok(())
    }

    fn cleanup(&self, filters: &mut Vec<String>) {
        if self.denoise > 0 {
            let strength = f64::from(self.denoise) * 0.08;
            filters.push(format!("hqdn3d={strength}"));
        }
        if self.deband > 0 {
            let threshold = f64::from(self.deband) * 0.0004;
            filters.push(format!(
                "deband=1thr={threshold}:2thr={threshold}:3thr={threshold}"
            ));
        }
    }

    fn finish(&self, filters: &mut Vec<String>) {
        if self.brightness != 0 || self.contrast != 0 || self.saturation != 0 {
            filters.push(format!(
                "eq=brightness={:.4}:contrast={:.4}:saturation={:.4}",
                f64::from(self.brightness) / 200.0,
                1.0 + f64::from(self.contrast) / 100.0,
                1.0 + f64::from(self.saturation) / 100.0
            ));
        }
        if self.detail != 0 {
            filters.push(format!(
                "unsharp=3:3:{}:3:3:0",
                f64::from(self.detail) / 100.0
            ));
        }
        if self.sharpen > 0 {
            let amount = f64::from(self.sharpen) / 100.0;
            filters.push(match self.method {
                Sharpen::Adaptive => format!("cas=strength={amount}:planes=1"),
                Sharpen::Unsharp => format!("unsharp=5:5:{}:5:5:0", amount * 2.0),
            });
        }
    }
}

impl Stream {
    pub fn display_size(&self) -> (u32, u32) {
        let ratio = self
            .sample_aspect_ratio
            .split_once(':')
            .and_then(|(a, b)| Some(positive_number(a)? / positive_number(b)?))
            .unwrap_or(1.0);
        let (w, h, sar) = if matches!(self.rotation(), 90 | 270) {
            (self.height, self.width, 1.0 / ratio)
        } else {
            (self.width, self.height, ratio)
        };
        (((f64::from(w) * sar) as u32 & !1).max(2), (h & !1).max(2))
    }
}

impl Encode {
    pub fn output_size(&self, source: &Source) -> (u32, u32) {
        if self.codec == Codec::Copy {
            return (source.video.width, source.video.height);
        }
        let (w, h) = self.crop.map_or_else(|| source.video.display_size(), |crop| crop.size());
        if let Some(scale) = self.upscale {
            let even = |v: u32| ((f64::from(v) * scale / 2.0).round() as u32).saturating_mul(2);
            (even(w), even(h))
        } else {
            self.width.zip(self.height).unwrap_or((w, h))
        }
    }

    pub fn validate_picture(&self, source: &Source) -> Result<()> {
        self.validate_framing(source)?;
        stabilization::Plan::new(self, source)?;
        self.picture.validate()?;
        self.color.validate(&source.video)?;
        ensure!(
            !self.ten_bit || matches!(self.codec, Codec::Hevc | Codec::Av1),
            "10-bit output requires HEVC or AV1."
        );
        ensure!(
            self.codec != Codec::Copy || (!self.picture.active() && self.upscale.is_none()),
            "Choose an encoder to apply upscaling or picture filters."
        );
        if let Some(scale) = self.upscale {
            ensure!(
                self.width.is_none() && self.height.is_none() && (1.0..=4.0).contains(&scale),
                "Use either fixed dimensions or a scale factor between 1× and 4×."
            );
            let (w, h) = self.output_size(source);
            ensure!(
                (16..=8192).contains(&w) && (16..=8192).contains(&h),
                "This scale would produce {w} × {h}. Choose a smaller scale or fixed dimensions within 16–8192 pixels."
            );
        }
        Ok(())
    }

    // Shared by the encoder, still and animated thumbnails, and comparison preview.
    pub(super) fn picture_filters(&self, source: &Source, sampling: Option<String>) -> Vec<String> {
        let mut filters = Vec::new();
        if self.picture.deinterlace {
            filters.push("bwdif=mode=send_frame:parity=auto:deint=all".into());
        }
        filters.extend(self.speed_filter());
        if let Some(sample) = sampling {
            filters.push(sample);
        }
        self.picture.cleanup(&mut filters);
        if let Some(crop) = self.crop {
            filters.extend(self.normalization());
            filters.push(crop.filter());
            filters.push("setsar=1".into());
        }
        let (w, h) = self.output_size(source);
        let scaler = self.scaler.flag();
        let extra = if self.precise_scaling {
            "+accurate_rnd+full_chroma_int"
        } else {
            ""
        };
        let scale = format!("scale={w}:{h}:flags={scaler}{extra}");
        if self.width.is_some() && self.fit != Fit::Stretch {
            filters.extend(self.normalization());
            match self.fit {
                Fit::Pad => filters.extend([
                    format!("{scale}:force_original_aspect_ratio=decrease:force_divisible_by=2"),
                    format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"),
                ]),
                Fit::Crop => filters.extend([
                    format!("{scale}:force_original_aspect_ratio=increase:force_divisible_by=2"),
                    format!("crop={w}:{h}"),
                ]),
                Fit::Stretch => unreachable!(),
            }
        } else if self.upscale.is_some() || self.width.is_some() {
            filters.push(scale);
        } else if self.crop.is_none() {
            filters.extend(self.normalization());
        }
        if self.upscale.is_some() || self.width.is_some() {
            filters.push("setsar=1".into());
        }
        self.picture.finish(&mut filters);
        self.color
            .filters(&source.video, self.ten_bit, &mut filters);
        filters
    }

    fn normalization(&self) -> [String; 2] {
        [
            "scale='max(2,trunc(iw*if(gt(sar,0),sar,1)/2)*2)':'max(2,trunc(ih/2)*2)'".into(),
            "setsar=1".into(),
        ]
    }

    pub fn comparison_plan(&self, source: &Source, time: f64) -> Result<ThumbnailPlan> {
        let mut adjusted = self.clone();
        adjusted.thumbnail_mode = ThumbnailMode::Frame;
        adjusted.thumbnail = Some(time);
        let mut plan = adjusted.thumbnail_plan(source)?;
        let after = plan.filters.join(",");
        adjusted.picture = Picture::default();
        adjusted.scaler = Scaler::Bicubic;
        adjusted.precise_scaling = false;
        let before = adjusted.picture_filters(source, None).join(",");
        let crop = "crop='min(256,iw)':'min(224,ih)',format=yuv420p";
        plan.filters = vec![format!(
            "split[base][processed];[base]{before},{crop}[l];[processed]{after},{crop}[r];[l][r]hstack=inputs=2"
        )];
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_settings_and_limits() -> Result<()> {
        let source = Source {
            video: Stream {
                width: 3840,
                height: 2160,
                codec_name: "h264".into(),
                ..Default::default()
            },
            audio: vec![],
            seconds: Some(1.0),
            format: "mp4".into(),
        };
        let mut options: Encode = serde_json::from_str(r#"{"codec":"auto"}"#)?;
        assert!(options.automatic());
        options.peak = Some(15000);
        options.validate(&source)?;
        assert!(!options.automatic());
        options.peak = None;
        options.advanced.profile = delivery::Profile::Baseline;
        options.bframes = Some(2);
        assert!(options.validate(&source).is_err());
        options.sync_encoder();
        assert_eq!(options.bframes, None);
        options.validate(&source)?;
        options.advanced = Default::default();
        options.picture.sharpen = 35;
        assert!(!options.automatic());
        options.codec = Codec::Copy;
        assert!(options.validate(&source).is_err());
        options.codec = Codec::H264;
        options.picture.sharpen = 101;
        assert!(options.validate(&source).is_err());
        options.picture = Picture::default();
        options.ten_bit = true;
        assert!(options.validate(&source).is_err());
        options.ten_bit = false;
        options.upscale = Some(2.0);
        options.validate(&source)?;
        assert_eq!(options.output_size(&source), (7680, 4320));
        options.upscale = Some(3.0);
        assert!(options.validate(&source).is_err());
        options.upscale = Some(1.5);
        options.width = Some(1280);
        options.height = Some(720);
        assert!(options.validate(&source).is_err());
        Ok(())
    }

    #[test]
    fn native_and_filtered_video_exports() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let dir = tempfile::tempdir()?;
        let clip = dir.path().join("input.mp4");
        let mut generator = ffmpeg();
        generator
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:r=24:d=1",
                "-c:v",
                "libx264",
            ])
            .arg(&clip);
        run(generator, &cancel, Some(Duration::from_secs(30)), |_| {})?;
        let source = probe(&clip, &cancel)?;
        let hash = |path: &Path| {
            let mut cmd = ffmpeg();
            cmd.args(["-v", "error", "-i"])
                .arg(path)
                .args(["-map", "0:v:0", "-c:v", "copy", "-f", "hash", "-"]);
            run(cmd, &cancel, Some(Duration::from_secs(30)), |_| {})
        };
        let original = hash(&clip)?;
        assert!(original.contains("SHA256="));
        let copy = dir.path().join("native.mp4");
        let mut options = Encode {
            codec: Codec::Copy,
            ..Default::default()
        };
        encode(&clip, &copy, &source, &options, &cancel, &mut |_, _| {})?;
        assert_eq!(original, hash(&copy)?);

        options.codec = Codec::Auto;
        options.picture.sharpen = 48;
        let crisp = dir.path().join("crisp.mp4");
        encode(&clip, &crisp, &source, &options, &cancel, &mut |_, _| {})?;
        assert_ne!(original, hash(&crisp)?);
        let encoded = probe(&crisp, &cancel)?;
        assert_eq!(encoded.video.display_size(), (160, 90));
        assert_eq!(encoded.video.fps(), Some(24.0));

        options.codec = Codec::Hevc;
        options.ten_bit = true;
        options.upscale = Some(2.0);
        options.scaler = Scaler::Lanczos;
        options.fps = Some(12.0);
        options.picture = Picture {
            sharpen: 30,
            detail: 10,
            method: Sharpen::Unsharp,
            denoise: 15,
            deband: 20,
            deinterlace: true,
            brightness: 5,
            contrast: 10,
            saturation: -10,
        };
        let output = dir.path().join("filtered.mp4");
        encode(&clip, &output, &source, &options, &cancel, &mut |_, _| {})?;
        let encoded = probe(&output, &cancel)?;
        assert_eq!(encoded.video.display_size(), (320, 180));
        assert_eq!(encoded.video.fps(), Some(12.0));
        assert_eq!(encoded.video.pix_fmt, "yuv420p10le");
        assert_eq!(encoded.video.codec_name, "hevc");
        options
            .comparison_plan(&source, 0.2)?
            .render(&clip, dir.path(), &cancel)?;
        let frame = probe(&dir.path().join("preview.jpg"), &cancel)?;
        assert_eq!((frame.video.width, frame.video.height), (512, 180));
        options.thumbnail_mode = ThumbnailMode::Gif;
        options
            .thumbnail_plan(&source)?
            .render(&clip, dir.path(), &cancel)?;
        Ok(())
    }
}
