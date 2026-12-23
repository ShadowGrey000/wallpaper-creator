pub mod batch;

use crate::{
    media::{self, Audio, Codec, Device, Encode, Hardware, Source, ThumbnailMode},
    project::{self, Kit, Values},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Creation {
    pub kit: PathBuf,
    pub control: bool,
    pub settings: Values,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modules: Option<BTreeSet<String>>,
    pub video: Encode,
    pub folder: PathBuf,
    pub apply: bool,
}

impl Creation {
    pub fn kit_for(&self, presets: &Path) -> Result<Kit> {
        let mut kit = Kit::load(presets.join(&self.kit))
            .context("The saved kit is unavailable. Choose a different creation preset.")?;
        if let Some(modules) = &self.modules {
            kit.composition.select(modules.clone())?;
        }
        kit.validate_assets()?;
        Ok(kit)
    }

    pub fn adapt(
        &mut self,
        source: &Source,
        hardware: &Hardware,
        title: String,
    ) -> Vec<&'static str> {
        let mut notes = Self::adapt_encode(&mut self.video, source, hardware, title);
        Self::adapt_thumbnail(&mut self.video, source, &mut notes);
        notes
    }

    fn adapt_encode(
        video: &mut Encode,
        source: &Source,
        hardware: &Hardware,
        title: String,
    ) -> Vec<&'static str> {
        video.title = title;
        let mut notes = Vec::new();
        if video.codec == Codec::Copy && !source.can_keep() {
            video.codec = Codec::Auto;
            notes.push("automatic encoding");
        }
        if !media::is_supported(hardware, video.device, video.codec, video.ten_bit) {
            video.device = Device::Cpu;
            video.quality = None;
            if video.software_av1() {
                video.peak = None;
                video.buffer = None;
                if video.rate == media::Rate::Cbr {
                    video.rate = media::Rate::Bitrate;
                }
            }
            video.sync_encoder();
            notes.push("CPU encoding");
        }
        let bounds = source.video.display_size();
        let fits = |crop: media::framing::Crop| {
            bounds.0 >= 2 && bounds.1 >= 2 && crop == crop.clamped(bounds)
        };
        if video.crop.is_some_and(|crop| !fits(crop)) {
            video.crop = None;
            notes.push("full frame, the saved crop doesn't fit");
        }
        if video.framing_subject.is_some_and(|crop| !fits(crop)) {
            video.framing_subject = None;
        }
        if video.upscale.is_some() {
            let (w, h) = video.output_size(source);
            if !(16..=8192).contains(&w) || !(16..=8192).contains(&h) {
                video.upscale = None;
                notes.push("scaled size out of range, keeping native resolution");
            }
        }
        if let Some(duration) = source.seconds {
            if video.start.is_some_and(|start| start >= duration) {
                video.start = None;
                notes.push("trim starts at zero");
            }
            if video.end.is_some_and(|end| end > duration) {
                video.end = None;
                notes.push("trim ends at clip end");
            }
        }
        if video
            .audio_index
            .is_some_and(|i| !source.audio.iter().any(|a| a.index == i))
        {
            video.audio_index = None;
            notes.push("default audio track");
        }
        let audio = source
            .audio
            .iter()
            .find(|a| Some(a.index) == video.audio_index)
            .or(source.audio.first());
        if video.audio == Audio::Copy && audio.is_some_and(|a| a.codec_name != "aac") {
            video.audio = Audio::Auto;
            notes.push("automatic audio");
        }
        notes
    }

    pub fn adapt_thumbnail(video: &mut Encode, source: &Source, notes: &mut Vec<&'static str>) {
        if video.thumbnail_mode == ThumbnailMode::Custom
            && !video.thumbnail_image.as_ref().is_some_and(|p| p.is_file())
        {
            video.thumbnail_mode = ThumbnailMode::Frame;
            notes.push("missing custom image, using video frame");
        }
        if let Some(length) = video.clip_length(source) {
            if video.thumbnail_mode == ThumbnailMode::Gif && length < 0.2 {
                video.thumbnail_mode = ThumbnailMode::Frame;
                notes.push("clip too short for GIF, using video frame");
            }
            if video.thumbnail_mode != ThumbnailMode::Custom
                && video.thumbnail.is_some_and(|t| {
                    t >= length || (video.thumbnail_mode == ThumbnailMode::Gif && t + 0.2 > length)
                })
            {
                video.thumbnail = None;
                notes.push("thumbnail at start");
            }
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Library {
    pub active: Option<String>,
    pub entries: BTreeMap<String, Creation>,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let lib: Self = serde_json::from_value(project::read_json(path)?)?;
        ensure!(
            lib.active
                .as_ref()
                .is_none_or(|key| lib.entries.contains_key(key)),
            "Missing active creation preset."
        );
        Ok(lib)
    }

    pub fn change(
        &mut self,
        path: &Path,
        active: Option<String>,
        entry: Option<Creation>,
    ) -> Result<()> {
        let mut next = self.clone();
        if let Some(mut item) = entry {
            let name = active.as_deref().context("Enter a preset name.")?;
            ensure!(!name.trim().is_empty(), "Enter a preset name.");
            item.video.title.clear();
            next.entries.insert(name.to_owned(), item);
        }
        ensure!(
            active
                .as_ref()
                .is_none_or(|key| next.entries.contains_key(key)),
            "Unknown creation preset."
        );
        next.active = active;
        project::write_json(path, &serde_json::to_value(&next)?)?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{GifMotion, GifSettings};
    use serde_json::json;

    #[test]
    fn creation_roundtrip_and_shorter_drop() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("creation-presets.json");
        let mut lib = Library::load(&path)?;
        let recipe = Creation {
            kit: "control-resonant-1".into(),
            modules: None,
            control: true,
            settings: json!({"resonant_glitch_enabled":true,"resonant_glitch_strength":0.58,"resonant_audio_mute":true}).as_object().unwrap().clone(),
            folder:dir.path().to_owned(),
            apply:false,
            video: Encode {
                advanced:media::delivery::Advanced{profile:media::delivery::Profile::High,tune:media::delivery::Tune::Animation,..Default::default()},
                color:media::color::Color{space:media::color::Space::Rec709,levels:media::color::Levels::Video,..Default::default()},
                upscale:Some(2.0), scaler:media::Scaler::Lanczos, picture:media::Picture{sharpen:45,..Default::default()},
                title:"old video".into(),fps:Some(60.0),start:Some(9.0),end:Some(16.0),
                crop:Some(media::framing::Crop{left:0,top:0,right:1920,bottom:800}),
                audio_index:Some(2),thumbnail_mode:ThumbnailMode::Gif,thumbnail:Some(5.0),
                gif:GifSettings{motion:GifMotion::PingPong,..Default::default()},..Default::default()
            },
        };
        lib.change(&path, Some("Night".into()), Some(recipe))?;
        let mut loaded = Library::load(&path)?;
        assert_eq!(loaded.active.as_deref(), Some("Night"));
        let mut item = loaded.entries["Night"].clone();
        assert!(item.video.title.is_empty());
        assert_eq!(item.settings["resonant_glitch_strength"], 0.58);
        assert_eq!(item.settings["resonant_audio_mute"], true);
        let file = dir.path().join("short.mp4");
        let mut cmd = media::command("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30:d=1",
        ])
        .arg(&file);
        assert!(cmd.status()?.success());
        let source = media::probe(&file, &std::sync::atomic::AtomicBool::new(false))?;
        let notes = item.adapt(&source, &Hardware::new(), "short".into());
        assert!(!notes.is_empty());
        assert_eq!(item.video.title, "short");
        assert_eq!(item.video.fps, Some(60.0));
        assert_eq!(item.video.output_size(&source), (640, 360));
        assert_eq!(item.video.scaler, media::Scaler::Lanczos);
        assert_eq!(item.video.picture.sharpen, 45);
        assert_eq!(item.video.advanced.profile, media::delivery::Profile::High);
        assert_eq!(item.video.advanced.tune, media::delivery::Tune::Animation);
        assert_eq!(item.video.color.space, media::color::Space::Rec709);
        assert_eq!(item.video.color.levels, media::color::Levels::Video);
        assert_eq!(item.video.gif.motion, GifMotion::PingPong);
        assert_eq!(item.video.crop, None);
        assert_eq!(item.video.start, None);
        assert_eq!(item.video.end, None);
        assert_eq!(item.video.thumbnail, None);
        assert_eq!(item.video.audio_index, None);
        item.video.validate(&source)?;
        loaded.change(&path, None, None)?;
        let after = Library::load(&path)?;
        assert!(after.active.is_none());
        assert_eq!(after.entries["Night"].video.start, Some(9.0));
        Ok(())
    }
}
