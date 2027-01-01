//! Several videos in one wallpaper that crossfade by time of day or in turn.
use super::*;
use crate::media::{self, Audio, Encode, Fit};
use std::sync::atomic::AtomicBool;

const LAYERS: &str = "Creator - Scene video ";
const KEYS: &str = "creator_videos_";
pub const MOST: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    TimeOfDay,
    InTurn,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::TimeOfDay, Self::InTurn];

    pub fn label(self) -> &'static str {
        match self {
            Self::TimeOfDay => "By time of day",
            Self::InTurn => "In turn",
        }
    }

    fn value(self) -> &'static str {
        match self {
            Self::TimeOfDay => "time",
            Self::InTurn => "turn",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    /// The wallpaper's own video.
    Main,
    /// Extra video number N that the project already has.
    Kept(usize),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub origin: Origin,
    pub name: String,
    /// When it starts, in minutes after midnight.
    pub start: u32,
}

/// The first clip is always the wallpaper's own video.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    pub mode: Mode,
    pub minutes: u32,
    pub fade: u32,
    pub clips: Vec<Clip>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            mode: Mode::TimeOfDay,
            minutes: 30,
            fade: 4,
            clips: vec![Clip { origin: Origin::Main, name: "Main video".into(), start: 7 * 60 }],
        }
    }
}

pub fn clock(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

pub fn parse_clock(text: &str) -> Option<u32> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let (hours, minutes) = (hours.parse::<u32>().ok()?, minutes.parse::<u32>().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

fn stem(number: usize) -> String {
    format!("creator_video_{number}")
}

pub fn load(path: &Path) -> Result<Schedule> {
    let metadata = read_json(path)?;
    let scene = read_editor_scene(path)?;
    let mut schedule = Schedule::default();
    let count = scene["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|layer| layer["name"].as_str().is_some_and(|name| name.starts_with(LAYERS)))
        .count();
    if count == 0 {
        return Ok(schedule);
    }
    let read = |key: &str| property(&metadata, &format!("{KEYS}{key}"));
    if read("mode") == "turn" {
        schedule.mode = Mode::InTurn;
    }
    schedule.minutes = read("minutes").as_f64().unwrap_or(30.0) as u32;
    schedule.fade = read("fade").as_f64().unwrap_or(4.0) as u32;
    let start = |number: usize| {
        read(&format!("start_{number}")).as_str().and_then(parse_clock).unwrap_or(0)
    };
    schedule.clips[0].start = start(0);
    for number in 1..=count {
        let text = metadata["general"]["properties"][format!("{KEYS}start_{number}")]["text"]
            .as_str()
            .and_then(|text| text.strip_suffix(" starts at"))
            .unwrap_or("Video");
        schedule.clips.push(Clip {
            origin: Origin::Kept(number),
            name: text.into(),
            start: start(number),
        });
    }
    Ok(schedule)
}

fn validate(schedule: &Schedule) -> Result<()> {
    ensure!(
        !schedule.clips.is_empty() && schedule.clips.len() <= MOST + 1,
        "A wallpaper can have up to {MOST} extra videos."
    );
    if schedule.mode == Mode::TimeOfDay {
        let mut starts: Vec<_> = schedule.clips.iter().map(|clip| clip.start).collect();
        starts.sort_unstable();
        starts.dedup();
        ensure!(
            starts.len() == schedule.clips.len(),
            "Give every video its own start time."
        );
    }
    Ok(())
}

fn encode(
    source: &Path,
    folder: &Path,
    number: usize,
    size: (u32, u32),
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<()> {
    let info = media::probe(source, cancel)?;
    let options = Encode {
        width: Some(size.0),
        height: Some(size.1),
        fit: Fit::Crop,
        audio: Audio::Mute,
        ..Default::default()
    };
    let mp4 = folder.join(format!("{}.mp4", stem(number)));
    media::encode_plain(source, &mp4, &info, &options, cancel, &mut report)?;
    let ready = media::probe(&mp4, cancel)?;
    ensure!(
        (ready.video.width, ready.video.height) == size,
        "The encoded dimensions do not match the wallpaper."
    );
    media::texture(
        &mp4,
        &folder.join(format!("{}.tex", stem(number))),
        size.0,
        size.1,
        cancel,
        &mut report,
    )
}

fn specs(schedule: &Schedule) -> Vec<(String, Value)> {
    let mut specs = vec![
        ("group".into(), json!({"type": "group", "text": "Videos"})),
        (
            "mode".into(),
            json!({"type": "combo", "text": "Change videos", "value": schedule.mode.value(),
                "options": Mode::ALL.map(|mode| json!({"label": mode.label(), "value": mode.value()}))}),
        ),
        (
            "minutes".into(),
            json!({"type": "slider", "text": "Minutes per video", "value": schedule.minutes,
                "min": 1, "max": 240, "step": 1, "fraction": false, "condition": "creator_videos_mode.value == 'turn'"}),
        ),
        (
            "fade".into(),
            json!({"type": "slider", "text": "Crossfade seconds", "value": schedule.fade,
                "min": 0, "max": 30, "step": 1, "fraction": false}),
        ),
    ];
    for (number, clip) in schedule.clips.iter().enumerate() {
        specs.push((
            format!("start_{number}"),
            json!({"type": "textinput", "text": format!("{} starts at", clip.name),
                "value": clock(clip.start), "condition": "creator_videos_mode.value == 'time'"}),
        ));
    }
    specs.push(("group_end".into(), json!({"type": "groupend", "text": ""})));
    specs.into_iter().map(|(key, spec)| (format!("{KEYS}{key}"), spec)).collect()
}

/// Saves the schedule. New clips are prepared first, so a failed or canceled
/// job leaves the wallpaper as it was.
pub fn save(
    path: &Path,
    schedule: &Schedule,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<()> {
    validate(schedule)?;
    let existing = load(path)?.clips.len() - 1;
    let mut draft = Draft::open(path)?;
    let main = draft.main_video()?;
    let video = draft.scene["objects"][main].clone();
    let canvas = &draft.scene["general"]["orthogonalprojection"];
    let model = read_json(&draft.folder.join("models/wallpaper_video.json"))?;
    let side = |name: &str| {
        model[name]
            .as_u64()
            .or_else(|| canvas[name].as_u64())
            .filter(|side| *side > 0)
            .map(|side| side as u32)
            .context("The wallpaper has no size.")
    };
    let size = (side("width")?, side("height")?);
    let work = tempfile::Builder::new()
        .prefix(".wallpaper-creator-videos-")
        .tempdir_in(draft.folder.parent().context("Missing parent folder")?)?;
    let extra = &schedule.clips[1..];
    let fresh = extra
        .iter()
        .filter(|clip| matches!(clip.origin, Origin::File(_)))
        .count()
        .max(1) as f32;
    let mut done = 0.0;
    let mut moved = Vec::new();
    for (number, clip) in (1..).zip(extra) {
        match &clip.origin {
            Origin::Main => bail!("The main video can only be first."),
            Origin::Kept(old) if *old == number => {}
            Origin::Kept(old) => {
                for extension in ["mp4", "tex"] {
                    fs::copy(
                        draft.folder.join("materials").join(format!("{}.{extension}", stem(*old))),
                        work.path().join(format!("{}.{extension}", stem(number))),
                    )?;
                }
                moved.push(number);
            }
            Origin::File(source) => {
                encode(source, work.path(), number, size, cancel, |_, fraction| {
                    report(&format!("Preparing {}", clip.name), (done + fraction) / fresh * 0.95);
                })
                .with_context(|| format!("Preparing {}", clip.name))?;
                done += 1.0;
                moved.push(number);
            }
        }
    }
    report("Updating the wallpaper", 0.97);
    ensure!(!cancel.load(std::sync::atomic::Ordering::Relaxed), "Canceled.");
    draft.remove_layers(LAYERS);
    if extra.is_empty() {
        draft.set_properties(KEYS, Vec::new())?;
    } else {
        draft.set_properties(KEYS, specs(schedule))?;
    }
    let first_id = draft.next_id();
    let main = draft.main_video()?;
    for (index, number) in (1..=extra.len()).enumerate() {
        let script = |tail: &str| {
            format!(
                "'use strict';\nconst creatorNumber = {number};\nconst creatorCount = {};\n{}{tail}",
                extra.len() + 1,
                include_str!("videos.js")
            )
        };
        let layer = json!({
            "id": first_id + index as i64,
            "name": format!("{LAYERS}{number}"),
            "image": format!("models/{}.json", stem(number)),
            "origin": video["origin"], "size": video["size"], "angles": video["angles"],
            "scale": video["scale"], "parallaxDepth": video["parallaxDepth"],
            "alpha": {"value": 0, "script": script("\nexport function init() { return update(); }\nexport function update() { return creatorAlpha(); }\n")},
            "visible": {"value": true, "script": script("\nexport function init() { return update(); }\nexport function update() { return creatorAlpha() > 0; }\n")},
        });
        draft.layers().insert(main + 1 + index, layer);
    }
    let materials = draft.folder.join("materials");
    for number in 1..=extra.len() {
        let name = stem(number);
        write_json(
            &draft.folder.join(format!("models/{name}.json")),
            &json!({"width": size.0, "height": size.1, "material": format!("materials/{name}.json"), "nopadding": true}),
        )?;
        let mut material = read_json(&materials.join("wallpaper_video.json"))?;
        material["passes"][0]["textures"] = json!([name]);
        write_json(&materials.join(format!("{name}.json")), &material)?;
        fs::copy(
            materials.join("wallpaper_video.tex-json"),
            materials.join(format!("{name}.tex-json")),
        )?;
        for extension in ["mp4", "tex"].into_iter().filter(|_| moved.contains(&number)) {
            let file = format!("{name}.{extension}");
            fs::rename(work.path().join(&file), materials.join(&file))
                .with_context(|| format!("{file} is in use. Close the wallpaper and try again."))?;
        }
    }
    let folder = draft.folder.clone();
    draft.save()?;
    for number in extra.len() + 1..=existing {
        let name = stem(number);
        let _ = fs::remove_file(folder.join(format!("models/{name}.json")));
        for extension in ["json", "tex-json", "mp4", "tex"] {
            let _ = fs::remove_file(materials.join(format!("{name}.{extension}")));
        }
    }
    Ok(())
}
