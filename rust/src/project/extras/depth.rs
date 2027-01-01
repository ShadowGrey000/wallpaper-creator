//! Depth for pictures: near parts move more than far ones as the mouse moves.
use super::*;
use crate::{ai, media};
use std::sync::atomic::AtomicBool;

const KEYS: &str = "creator_depth_";
const EFFECT: &str = "effects/creator_depth/effect.json";
const MATERIAL: &str = "materials/effects/creator_depth.json";
const SHADERS: [(&str, &str); 2] = [
    ("shaders/effects/creator_depth.vert", include_str!("depth.vert")),
    ("shaders/effects/creator_depth.frag", include_str!("depth.frag")),
];
const MAP: &str = "creator_depth";

fn effects(layer: &Value) -> impl Iterator<Item = &Value> {
    layer["effects"].as_array().into_iter().flatten()
}

fn ours(effect: &Value) -> bool {
    effect["file"] == EFFECT
}

pub fn active(path: &Path) -> Result<bool> {
    let draft = Draft::open(path)?;
    let main = draft.main_video()?;
    Ok(effects(&draft.scene["objects"][main]).any(ours))
}

pub fn add(path: &Path, cancel: &AtomicBool, mut report: impl FnMut(&str, f32)) -> Result<()> {
    let folder = path.parent().context("Invalid project folder.")?;
    let work = tempfile::tempdir()?;
    let frame = work.path().join("frame.png");
    let mut command = media::ffmpeg();
    command
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(folder.join("materials/wallpaper_video.mp4"))
        .args(["-frames:v", "1", "-pix_fmt", "rgb24"])
        .arg(&frame);
    report("Reading the wallpaper", 0.1);
    media::run(command, cancel, None, |_| {})?;
    report("Finding near and far parts", 0.3);
    let map = ai::depth_map(&image::open(&frame)?.to_rgb8())?;
    // Soft edges hide the small gaps that open up behind near objects.
    let map = image::imageops::blur(&map, 1.2);
    report("Updating the wallpaper", 0.9);
    install(path, &map)
}

fn install(path: &Path, map: &image::GrayImage) -> Result<()> {
    let mut draft = Draft::open(path)?;
    let id = draft.next_id();
    let main = draft.main_video()?;
    let layer = &mut draft.scene["objects"][main];
    let mut list: Vec<_> = effects(layer).filter(|effect| !ours(effect)).cloned().collect();
    list.push(json!({
        "file": EFFECT, "id": id, "name": "Creator depth",
        "visible": true,
        "passes": [{
            "id": id + 1,
            "constantshadervalues": {
                "strength": {"user": format!("{KEYS}strength"), "value": 0.5}
            }
        }]
    }));
    layer["effects"] = json!(list);
    // The effect moves the picture itself, so the layer stays still.
    layer["parallaxDepth"] = json!("0 0");
    // Wallpaper Engine follows the mouse only while camera parallax is on.
    let parallax = &mut draft.scene["general"]["cameraparallax"];
    if let Some(key) = parallax["user"].as_str().map(str::to_owned) {
        parallax["value"] = json!(true);
        draft.metadata["general"]["properties"][key]["value"] = json!(true);
    } else {
        *parallax = json!(true);
    }
    draft.set_properties(KEYS, vec![
        (format!("{KEYS}group"), json!({"type": "group", "text": "Depth"})),
        (format!("{KEYS}strength"), json!({"type": "slider", "text": "Depth strength", "value": 0.5, "min": 0.0, "max": 1.5, "step": 0.05, "precision": 2})),
        (format!("{KEYS}group_end"), json!({"type": "groupend", "text": ""})),
    ])?;
    let materials = draft.folder.join("materials");
    image::DynamicImage::ImageLuma8(map.clone()).to_rgb8().save(materials.join(format!("{MAP}.png")))?;
    write_json(
        &materials.join(format!("{MAP}.tex-json")),
        &json!({"clampuvs": true, "format": "rgba8888", "nomip": true, "nonpoweroftwo": true, "pointfilter": false}),
    )?;
    let mut files = SHADERS.to_vec();
    let effect = json!({
        "version": 1, "name": "Creator depth", "group": "interactive",
        "passes": [{"material": MATERIAL, "bind": [{"name": "previous", "index": 0}]}],
        "dependencies": [MATERIAL, SHADERS[0].0, SHADERS[1].0]
    })
    .to_string();
    let material = json!({"passes": [{
        "shader": "effects/creator_depth", "blending": "normal", "cullmode": "nocull",
        "depthtest": "disabled", "depthwrite": "disabled", "textures": ["", MAP]
    }]})
    .to_string();
    files.extend([(EFFECT, effect.as_str()), (MATERIAL, material.as_str())]);
    for (name, text) in files {
        let file = draft.folder.join(name);
        fs::create_dir_all(file.parent().context("Invalid effect folder.")?)?;
        fs::write(file, text)?;
    }
    draft.save()
}

pub fn remove(path: &Path) -> Result<()> {
    let mut draft = Draft::open(path)?;
    let main = draft.main_video()?;
    let layer = &mut draft.scene["objects"][main];
    let list: Vec<_> = effects(layer).filter(|effect| !ours(effect)).cloned().collect();
    if list.is_empty() {
        layer.as_object_mut().context("Damaged video layer.")?.remove("effects");
    } else {
        layer["effects"] = json!(list);
    }
    layer["parallaxDepth"] = json!("1 1");
    draft.set_properties(KEYS, Vec::new())?;
    let folder = draft.folder.clone();
    draft.save()?;
    for name in [EFFECT, MATERIAL, SHADERS[0].0, SHADERS[1].0] {
        let _ = fs::remove_file(folder.join(name));
    }
    let _ = fs::remove_dir(folder.join("effects/creator_depth"));
    for extension in ["png", "tex-json"] {
        let _ = fs::remove_file(folder.join("materials").join(format!("{MAP}.{extension}")));
    }
    Ok(())
}
