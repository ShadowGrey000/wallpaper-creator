use crate::{
    media,
    project::{self, BuiltProject, Kit, Values},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Display {
    pub id: String,
    pub device: String,
    pub name: String,
    pub bounds: [i32; 4],
    pub work: [i32; 4],
    pub primary: bool,
    pub dpi: Option<u32>,
    pub rotation: Option<u32>,
}

impl Display {
    pub fn size(&self) -> [u32; 2] {
        [
            (self.bounds[2] - self.bounds[0]) as u32,
            (self.bounds[3] - self.bounds[1]) as u32,
        ]
    }

    pub fn stable(&self) -> bool {
        !self.id.is_empty()
    }

    pub fn label(&self) -> String {
        format!(
            "{} · {}",
            self.device.trim_start_matches(r"\\.\"),
            self.name
        )
    }
}

#[cfg(windows)]
pub fn detect() -> Result<Vec<Display>> {
    use std::{
        mem::{size_of, zeroed},
        ptr::null,
    };
    use windows_sys::Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::*,
        UI::{
            HiDpi::*,
            WindowsAndMessaging::{EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY},
        },
    };
    fn string(wide: &[u16]) -> String {
        String::from_utf16_lossy(&wide[..wide.iter().position(|&n| n == 0).unwrap_or(wide.len())])
    }
    fn rect(rect: RECT) -> [i32; 4] {
        [rect.left, rect.top, rect.right, rect.bottom]
    }
    unsafe extern "system" fn read(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
        // This callback runs synchronously on the enumerating thread.
        let displays = unsafe { &mut *(data as *mut Vec<Display>) };
        let mut info: MONITORINFOEXW = unsafe { zeroed() };
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) } == 0 {
            return 0;
        }
        let mut children = Vec::new();
        for index in 0.. {
            let mut child: DISPLAY_DEVICEW = unsafe { zeroed() };
            child.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if unsafe {
                EnumDisplayDevicesW(
                    info.szDevice.as_ptr(),
                    index,
                    &mut child,
                    EDD_GET_DEVICE_INTERFACE_NAME,
                )
            } == 0
            {
                break;
            }
            if child.StateFlags & DISPLAY_DEVICE_ACTIVE != 0 {
                children.push((
                    string(&child.DeviceID).to_lowercase(),
                    string(&child.DeviceString),
                ));
            }
        }
        let (id, name) = match children.as_slice() {
            [(id, name)] => (id.clone(), name.clone()),
            [] => (String::new(), "Display".into()),
            _ => (String::new(), "Mirrored displays".into()),
        };
        let (mut x, mut y) = (0, 0);
        let dpi = (unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) } >= 0
            && x > 0)
            .then_some(x);
        let mut mode: DEVMODEW = unsafe { zeroed() };
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let rotation = if unsafe {
            EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode)
        } != 0
            && mode.dmFields & DM_DISPLAYORIENTATION != 0
        {
            Some(unsafe { mode.Anonymous1.Anonymous2.dmDisplayOrientation } * 90)
        } else {
            None
        };
        displays.push(Display {
            id,
            name,
            dpi,
            rotation,
            device: string(&info.szDevice),
            bounds: rect(info.monitorInfo.rcMonitor),
            work: rect(info.monitorInfo.rcWork),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
        1
    }
    let mut displays: Vec<Display> = Vec::new();
    // Prevent coordinate virtualization on mixed-DPI desktops, including on worker threads.
    let prior = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    ensure!(
        !prior.is_null(),
        "Windows could not enter per-monitor DPI mode."
    );
    let ok = unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            null(),
            Some(read),
            (&mut displays as *mut Vec<Display>) as LPARAM,
        )
    };
    unsafe { SetThreadDpiAwarenessContext(prior) };
    ensure!(ok != 0, "Windows display enumeration failed.");
    let mut counts = BTreeMap::new();
    for display in &displays {
        *counts.entry(display.id.clone()).or_insert(0) += 1;
    }
    for display in &mut displays {
        if counts[&display.id] > 1 {
            display.id.clear();
        }
    }
    displays.sort_by(|a, b| {
        b.primary
            .cmp(&a.primary)
            .then_with(|| a.device.cmp(&b.device))
    });
    Ok(displays)
}

#[cfg(not(windows))]
pub fn detect() -> Result<Vec<Display>> {
    anyhow::bail!("Windows display detection is unavailable on this platform.")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Legacy,
    One(String),
    All,
}

pub fn requested(target: &Target, snapshot: &[Display]) -> Result<Vec<Display>> {
    let displays = match target {
        Target::Legacy => anyhow::bail!("Choose a display or All displays."),
        Target::One(id) => vec![resolve(id, snapshot)?.clone()],
        Target::All => snapshot.to_vec(),
    };
    ensure!(!displays.is_empty(), "No displays are connected.");
    Ok(displays)
}

pub fn resolve<'a>(id: &str, displays: &'a [Display]) -> Result<&'a Display> {
    displays
        .iter()
        .find(|display| display.stable() && display.id == id)
        .context("The selected display is disconnected or its identity is unavailable.")
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aspect {
    #[default]
    Display,
    Portrait,
    Ultrawide,
    Superwide,
}

impl Aspect {
    pub const ALL: [Self; 4] = [
        Self::Display,
        Self::Portrait,
        Self::Ultrawide,
        Self::Superwide,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Display => "Match display",
            Self::Portrait => "Portrait (9:16)",
            Self::Ultrawide => "Ultrawide (21:9)",
            Self::Superwide => "Superwide (32:9)",
        }
    }
    pub fn size(self, native: [u32; 2]) -> [u32; 2] {
        match self {
            Self::Display => native.map(|v| v & !1),
            Self::Portrait => [1080, 1920],
            Self::Ultrawide => [2520, 1080],
            Self::Superwide => [3840, 1080],
        }
    }
}

pub const WIDGETS: [(&str, &str); 3] = [("title", "Title"), ("clock", "Clock"), ("date", "Date")];
pub const POSITIONS: [&str; 9] = [
    "topleft",
    "top",
    "topright",
    "left",
    "center",
    "right",
    "bottomleft",
    "bottom",
    "bottomright",
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Variant {
    pub aspect: Aspect,
    pub fit: media::Fit,
    pub safe: bool,
    /// Left, top, right and bottom icon clearance in physical display pixels.
    pub margins: [u32; 4],
    pub positions: [Option<String>; 3],
}

impl Default for Variant {
    fn default() -> Self {
        Self {
            aspect: Aspect::Display,
            fit: media::Fit::Crop,
            safe: false,
            margins: [24; 4],
            positions: Default::default(),
        }
    }
}

impl Variant {
    pub fn taskbar_insets(&self, display: &Display) -> [f32; 4] {
        let [w, h] = display.size().map(|n| n.max(1) as f32);
        let scales = [w, h, w, h];
        let bounds = display.bounds;
        let work = display.work;
        [
            work[0] - bounds[0],
            work[1] - bounds[1],
            bounds[2] - work[2],
            bounds[3] - work[3],
        ]
        .map(|px| px.max(0))
        .into_iter()
        .zip(scales)
        .map(|(px, dim)| px as f32 / dim)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
    }

    pub fn insets(&self, display: &Display) -> Result<[f32; 4]> {
        let mut insets = self.taskbar_insets(display);
        let [w, h] = display.size().map(|n| n.max(1) as f32);
        for (i, dim) in [w, h, w, h].into_iter().enumerate() {
            insets[i] += self.margins[i] as f32 / dim;
        }
        ensure!(
            insets[0] + insets[2] < 0.8 && insets[1] + insets[3] < 0.8,
            "The taskbar and icon margins leave too little usable space."
        );
        Ok(insets)
    }

    pub fn options(&self, display: &Display, options: &media::Encode) -> Result<media::Encode> {
        ensure!(
            options.codec != media::Codec::Copy,
            "Choose an encoder to build display variants."
        );
        let [width, height] = self.aspect.size(display.size());
        Ok(media::Encode {
            width: Some(width),
            height: Some(height),
            upscale: None,
            fit: self.fit,
            ..options.clone()
        })
    }

    pub fn values(&self, kit: &Kit, base: &Values) -> Result<Values> {
        let mut values = base.clone();
        for ((key, _), position) in WIDGETS.into_iter().zip(&self.positions) {
            if let Some(position) = position {
                let key = format!("resonant_{key}_position");
                let value = json!(position);
                ensure!(
                    kit.specs()
                        .get(&key)
                        .is_some_and(|spec| project::valid(spec, &value)),
                    "The selected kit does not support {key} = {position}."
                );
                values.insert(key, value);
            }
        }
        Ok(values)
    }
}

const TEXT_OFFSETS: [[f32; 3]; 3] = [
    [88.0, 270.0, 82.0],
    [166.0, 190.0, 0.0],
    [246.0, 112.0, -76.0],
];
const TEXT_LIMITS: [f32; 3] = [0.23, 0.25, 0.10];

// Nominal anchors in top-left output coordinates. The scene subsequently stacks rows
// and clamps their measured height, which depends on the active text and runtime font.
pub fn text_anchor(
    [w, h]: [f32; 2],
    [l, t, r, b]: [f32; 4],
    widget: usize,
    safe: bool,
    position: &str,
    [dx, dy]: [f32; 2],
) -> [f32; 2] {
    let (left, top, right, bottom) = (w * l, h * t, w * (1.0 - r), h * (1.0 - b));
    let margin = ((right - left) * 0.12).min(88.0);
    let x = if position.contains("left") {
        left + margin
    } else if position.contains("right") {
        right - margin
    } else {
        (left + right) / 2.0
    };
    let height = bottom - top;
    let [top_gap, bottom_gap, center_gap] = if safe {
        std::array::from_fn(|i| {
            let offset = TEXT_OFFSETS[widget][i];
            offset.signum() * offset.abs().min(height * TEXT_LIMITS[i])
        })
    } else {
        TEXT_OFFSETS[widget]
    };
    let y = if position.contains("top") {
        top + top_gap
    } else if position.contains("bottom") {
        bottom - bottom_gap
    } else {
        (top + bottom) / 2.0 - center_gap
    };
    [(x + dx).clamp(left + margin, right - margin), y + dy]
}

pub fn apply_safe_frame(kit: &mut Kit, [left, top, right, bottom]: [f32; 4]) -> Result<()> {
    // Adjust the existing widget frame after cover cropping and before the kit lays out text.
    let patch = format!(
        r#"
    frame.left += width * {left};
    frame.right -= width * {right};
    frame.bottom += height * {bottom};
    frame.top -= height * {top};
    frame.width = frame.right - frame.left;
    frame.height = frame.top - frame.bottom;
    frame.centerX = (frame.left + frame.right) / 2;
    frame.centerY = (frame.bottom + frame.top) / 2;
    "#
    );
    let mut supported = false;
    for layer in kit.data["layers"]
        .as_array_mut()
        .context("Kit layers are missing.")?
    {
        let Some(script) = layer["origin"]["script"].as_str() else {
            continue;
        };
        let marker = "\tanchor = props[key + '_position']";
        if !script.contains(marker) {
            continue;
        }
        let mut script = script
            .replacen(marker, &format!("{patch}\n{marker}"), 1)
            .replace(
                "Math.min(88, width * 0.12)",
                "Math.min(88, frame.width * 0.12)",
            )
            .replace(" : canvas.x / 2;", " : frame.centerX;")
            .replace(" : engine.canvasSize.x / 2;", " : frame.centerX;")
            .replace(
                "width * (props.title_width",
                "frame.width * (props.title_width",
            );
        let [top_limit, bottom_limit, center_limit] = TEXT_LIMITS;
        for [top, bottom, center] in TEXT_OFFSETS {
            let center_offset = center.abs();
            let sign = if center < 0.0 { "-" } else { "" };
            script = script.replace(
                &format!("let y = top ? frame.top - {top} : bottom ? frame.bottom + {bottom} : frame.centerY + ({center});"),
                &format!("let y = top ? frame.top - Math.min({top}, frame.height * {top_limit}) : bottom ? frame.bottom + Math.min({bottom}, frame.height * {bottom_limit}) : frame.centerY + ({sign}Math.min({center_offset}, frame.height * {center_limit}));"),
            );
        }
        layer["origin"]["script"] = json!(script);
        supported = true;
    }
    ensure!(
        supported,
        "The selected kit has no compatible safe-area text widgets."
    );
    Ok(())
}

pub struct Export {
    pub display: Display,
    pub variant: Variant,
    pub label: String,
}

pub fn export(
    destination: &Path,
    input: &Path,
    kit: &Kit,
    control: bool,
    options: &media::Encode,
    values: &Values,
    items: &[Export],
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<Vec<PathBuf>> {
    let parent = destination
        .parent()
        .context("Missing variant export root.")?;
    ensure!(
        !destination.try_exists()?,
        "The planned export folder already exists."
    );
    ensure!(!items.is_empty(), "No display variants were planned.");
    let current = detect()?;
    for item in items {
        ensure!(
            resolve(&item.display.id, &current)? == &item.display,
            "{} changed. Review the export plan and retry.",
            item.display.label()
        );
    }
    let source = media::probe(input, cancel)?;
    let plans = items
        .iter()
        .map(|item| {
            let mut video = item.variant.options(&item.display, options)?;
            video.title = item.label.clone();
            video.validate(&source)?;
            let settings = item.variant.values(kit, values)?;
            let safe = item
                .variant
                .safe
                .then(|| item.variant.insets(&item.display))
                .transpose()?;
            Ok((video, settings, safe))
        })
        .collect::<Result<Vec<_>>>()?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".display-export-")
        .tempdir_in(parent)?;
    let batch = stage.path().join("variants");
    fs::create_dir(&batch)?;
    let mut paths = Vec::new();
    for (i, (video, settings, safe)) in plans.into_iter().enumerate() {
        let built: BuiltProject = media::build_with_safe_area(
            input,
            &batch,
            kit,
            control,
            &video,
            &settings,
            safe,
            cancel,
            |text, fraction| {
                report(
                    &format!("{} · {text}", video.title),
                    (i as f32 + fraction) / items.len() as f32,
                );
            },
        )?;
        paths.push(destination.join(built.path.strip_prefix(&batch)?));
    }
    ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
    ensure!(
        !destination.try_exists()?,
        "The planned export folder already exists."
    );
    fs::rename(&batch, destination).context("Saving the display variants")?;
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn portrait() -> Display {
        Display {
            id: "portrait".into(),
            name: "Portrait".into(),
            device: "DISPLAY2".into(),
            bounds: [-1080, -600, 0, 1320],
            work: [-1000, -600, 0, 1320],
            primary: false,
            dpi: Some(144),
            rotation: Some(90),
        }
    }

    #[test]
    fn margins_follow_the_work_area_at_both_ultrawide_sizes() -> Result<()> {
        let mut display = portrait();
        let mut variant = Variant {
            margins: [0; 4],
            safe: true,
            ..Default::default()
        };
        for aspect in [Aspect::Ultrawide, Aspect::Superwide] {
            variant.aspect = aspect;
            let size = variant.aspect.size(display.size()).map(|n| n as f32);
            assert_eq!(
                text_anchor(
                    size,
                    variant.insets(&display)?,
                    1,
                    true,
                    "topleft",
                    [0.0; 2]
                )[1],
                166.0
            );
            let left_anchor = text_anchor(
                size,
                variant.insets(&display)?,
                1,
                true,
                "topleft",
                [0.0; 2],
            )[0];
            display.work = [-1080, -540, 0, 1320];
            let top_anchor = text_anchor(
                size,
                variant.insets(&display)?,
                1,
                true,
                "topleft",
                [0.0; 2],
            );
            assert!((top_anchor[0] - 88.0).abs() < 0.001);
            assert!((top_anchor[1] - (166.0 + 60.0 * 1080.0 / 1920.0)).abs() < 0.001);
            assert!(top_anchor[0] < left_anchor);
            display.work = [-1000, -600, 0, 1320];
        }
        Ok(())
    }

    #[test]
    fn stable_variant_round_trip_and_missing_display() -> Result<()> {
        let display = portrait();
        let settings = BTreeMap::from([(
            display.id.clone(),
            Variant {
                aspect: Aspect::Portrait,
                fit: media::Fit::Pad,
                safe: true,
                margins: [10, 20, 30, 40],
                positions: [None, Some("top".into()), None],
            },
        )]);
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("variants.json");
        project::write_json(&file, &serde_json::to_value(&settings)?)?;
        let loaded: BTreeMap<String, Variant> = serde_json::from_value(project::read_json(&file)?)?;
        assert_eq!(
            serde_json::to_value(settings)?,
            serde_json::to_value(loaded)?
        );
        assert!(requested(&Target::One(display.id), &[]).is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Requires an interactive Windows desktop with two stable displays and FFmpeg"]
    fn export_two_live_display_variants_into_scratch() -> Result<()> {
        let displays = detect()?;
        for display in &displays {
            println!(
                "{} {:?}, DPI {:?}, rotation {:?}",
                display.label(),
                display.bounds,
                display.dpi,
                display.rotation
            );
        }
        ensure!(
            displays.len() >= 2 && displays.iter().all(Display::stable),
            "Two stable monitors are required."
        );
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source.mp4");
        let mut ffmpeg = media::ffmpeg();
        ffmpeg
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=12",
                "-t",
                "1",
                "-c:v",
                "libx264",
            ])
            .arg(&source);
        let cancel = AtomicBool::new(false);
        media::run(ffmpeg, &cancel, Some(Duration::from_secs(30)), |_| {})?;
        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let items: Vec<_> = displays
            .iter()
            .take(2)
            .enumerate()
            .map(|(index, display)| Export {
                display: display.clone(),
                label: format!("Scratch display {}", index + 1),
                variant: Variant {
                    aspect: if display.primary {
                        Aspect::Display
                    } else {
                        Aspect::Portrait
                    },
                    safe: true,
                    positions: [None, (!display.primary).then(|| "top".into()), None],
                    ..Default::default()
                },
            })
            .collect();
        let values = Values::from_iter([("resonant_clock_position".into(), json!("bottomright"))]);
        let dest = temp.path().join("exports");
        let paths = export(
            &dest,
            &source,
            &kit,
            true,
            &media::Encode::default(),
            &values,
            &items,
            &cancel,
            |_, _| {},
        )?;
        for (path, item) in paths.iter().zip(&items) {
            let built = BuiltProject::open(path.clone(), &kit)?;
            assert_eq!(
                [built.width, built.height],
                item.variant.aspect.size(item.display.size())
            );
            let specs = built.specs(&kit)?;
            assert_eq!(
                project::spec_values(&specs)["resonant_clock_position"],
                if item.display.primary {
                    "bottomright"
                } else {
                    "top"
                }
            );
            assert!(
                fs::read_to_string(path.with_file_name("scene.json"))?
                    .contains("frame.left += width *")
            );
        }
        Ok(())
    }
}
