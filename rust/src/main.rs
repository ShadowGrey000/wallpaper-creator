#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai;
mod creation;
mod cursor_art;
mod engine;
mod keyframes;
mod lut;
mod lyrics;
mod media;
mod monitors;
mod net;
mod presets;
mod preview;
mod private_files;
mod project;
mod quotes;
mod support;
mod ui;
mod weather;
mod web_export;
mod workshop;

use anyhow::{Context, Result, bail};
use project::Kit;
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

fn location() -> Result<(PathBuf, Arc<Kit>)> {
    let exe = env::current_exe()?;
    let adjacent = exe
        .parent()
        .context("Wallpaper Creator has no application folder.")?;
    let kit = env::var_os("WALLPAPER_CREATOR_KIT")
        .map(PathBuf::from)
        .or_else(|| {
            exe.ancestors()
                .find(|path| {
                    path.join("settings.json").is_file() && path.join("control-look.json").is_file()
                })
                .map(Path::to_owned)
        });
    if let Some(kit) = kit {
        return Ok((adjacent.into(), Arc::new(Kit::load(kit)?)));
    }
    // Prefer the base kit when optional recipes sort ahead of it. Looking further up
    // lets `cargo run` find the presets folder of a source checkout.
    for folder in adjacent.ancestors() {
        if let Ok(Some(kit)) = presets::kit(&folder.join("presets/control-resonant-1")) {
            return Ok((folder.into(), kit));
        }
    }
    let preset_dir = adjacent.join("presets");
    for entry in presets::list(&preset_dir)?
        .into_iter()
        .filter(|entry| entry.bundled)
    {
        if let Ok(Some(kit)) = presets::kit(&entry.path) {
            return Ok((adjacent.into(), kit));
        }
    }
    bail!("Put a full kit preset folder in presets next to Wallpaper Creator.exe.");
}

const HELP: &str = "\
Wallpaper Creator turns videos into editable Wallpaper Engine scenes.

Start it without arguments, or with video files, to open the window.

Projects
  --build <video> <folder> [request.json] [preset]   Build a wallpaper project, also from a picture
  --add-to-editor <project.json> <myprojects>        Copy a project into Wallpaper Engine
  --update-features <project.json> <kit>             Refresh kit layers and scripts
  --apply-preset <project.json> <preset.json>        Load preset values into a project
  --set-videos <project.json> <HH:MM> [<video> <HH:MM>]...
                                                     Crossfade videos by time of day
  --set-lyrics <project.json> [file.lrc]...          Show synced lyrics
  --set-depth <project.json> [off]                   Add picture depth (downloads the AI tool once)
  --save-preset <project.json> <folder> [name]       Save a project's settings
  --bundle-preset <preset.json> <folder> [name]      Package a preset with its kit

Kits
  --update-quotes <kit>                              Download the quote library
  --import-quotes <kit> <file>                       Add your own quotes
  --import-lut <folder> <file.cube>                  Use a color LUT
  --reset-lut <folder>                               Go back to neutral color
  --import-cursor <folder> <image>                   Use custom cursor artwork
  --reset-cursor <folder>                            Remove cursor artwork

Other
  --upscale <video> [photo]                          Upscale with AI (downloads the AI tool once)
  --probe <video>                                    Show stream details as JSON
  --hardware                                         List working hardware encoders
  --export-web <folder> [title] [settings.json] [keyframes.json] [asset]
                                                     Export an offline web clock
  --export-keyframes-scene <keyframes.json> <folder> Write SceneScript keyframes
  --stop-weather                                     Turn off live weather
  --version";

fn progress(status: &str, fraction: f32) {
    eprintln!("{:.0}% {status}", fraction * 100.0);
}

fn cli(args: &[std::ffi::OsString]) -> Result<()> {
    let arg = |index: usize| {
        args.get(index)
            .map(Path::new)
            .context("A path argument is missing. Run --help to see the arguments.")
    };
    let cancel = AtomicBool::new(false);
    match args.first().and_then(|v| v.to_str()).unwrap_or_default() {
        "--update-quotes" | "--import-quotes" => {
            let kit = Kit::load(arg(1)?.to_owned())?;
            let file = if args[0] == "--import-quotes" {
                Some(arg(2)?)
            } else {
                None
            };
            println!("{}", quotes::update(&kit, file, &cancel)?);
        }
        "--probe" => println!(
            "{}",
            serde_json::to_string(&media::probe(arg(1)?, &cancel)?)?
        ),
        "--hardware" => println!("{}", serde_json::to_string(&media::detect(&cancel)?)?),
        "--update-features" => {
            let kit = Kit::load(arg(2)?.to_owned())?;
            let project = project::BuiltProject::open(arg(1)?.into(), &kit)?;
            let backup = project::update_features(&project, &kit, &cancel, |_, _| {})?;
            if let Some(path) = backup {
                println!("{}", path.display());
            } else {
                println!("Already current");
            }
        }
        "--build" => {
            let preset = args.get(4).map(Path::new);
            let bundled_kit = preset.map(presets::kit).transpose()?.flatten();
            let kit = match bundled_kit {
                Some(kit) => kit,
                None => location()?.1,
            };
            let request = args
                .get(3)
                .map(|path| project::read_json(Path::new(path)))
                .transpose()?
                .unwrap_or_default();
            let control = request["profile"].as_str() != Some("clean");
            let options = if request["video"].is_object() {
                serde_json::from_value(request["video"].clone())?
            } else {
                media::Encode::default()
            };
            // Settings named in the request win over the preset's values.
            let mut values = match preset {
                Some(file) => presets::load(file, kit.specs())?,
                None => project::Values::default(),
            };
            values.extend(request["settings"].as_object().cloned().unwrap_or_default());
            std::fs::create_dir_all(arg(2)?).context("Creating the output folder")?;
            let motion = if request["picture"].is_object() {
                serde_json::from_value(request["picture"].clone())?
            } else {
                media::stills::Options::default()
            };
            let source = media::stills::clip(arg(1)?, &motion, &cancel, progress)?;
            let result = media::build(
                &source,
                arg(2)?,
                &kit,
                control,
                &options,
                &values,
                &cancel,
                progress,
            )?;
            println!("{}", result.path.display());
        }
        "--set-videos" => {
            use project::extras::videos::{self, Clip, Origin};
            let time = |index: usize| {
                args.get(index)
                    .and_then(|text| text.to_str())
                    .and_then(videos::parse_clock)
                    .context("Write each start time as HH:MM.")
            };
            let mut schedule = videos::Schedule::default();
            if args.len() > 2 {
                schedule.clips[0].start = time(2)?;
            }
            for index in (3..args.len()).step_by(2) {
                let file = arg(index)?;
                schedule.clips.push(Clip {
                    name: file.file_stem().unwrap_or_default().to_string_lossy().into(),
                    origin: Origin::File(media::stills::clip(
                        file,
                        &Default::default(),
                        &cancel,
                        progress,
                    )?),
                    start: time(index + 1)?,
                });
            }
            videos::save(arg(1)?, &schedule, &cancel, progress)?;
            println!("{} extra videos", schedule.clips.len() - 1);
        }
        "--set-lyrics" => {
            use project::extras::lyrics;
            let songs = args[2.min(args.len())..]
                .iter()
                .map(|file| lyrics::read_file(Path::new(file)))
                .collect::<Result<Vec<_>>>()?;
            lyrics::save(arg(1)?, &songs)?;
            println!("{} songs with lyrics", songs.len());
        }
        "--set-depth" => {
            use project::extras::depth;
            if args.get(2).is_some_and(|word| word == "off") {
                depth::remove(arg(1)?)?;
                println!("Depth removed");
            } else {
                ai::Tool::Depth.install_if_missing(&cancel, progress)?;
                depth::add(arg(1)?, &cancel, progress)?;
                println!("Depth added");
            }
        }
        "--upscale" => {
            ai::Tool::Upscaler.install_if_missing(&cancel, progress)?;
            let detail = if args.get(2).is_some_and(|word| word == "photo") {
                ai::Detail::Photo
            } else {
                ai::Detail::Fast
            };
            let source = media::probe(arg(1)?, &cancel)?;
            println!("{}", ai::upscale_video(arg(1)?, &source, detail, &cancel, progress)?.display());
        }
        "--add-to-editor" => {
            let (_, kit) = location()?;
            let project = project::BuiltProject::open(arg(1)?.into(), &kit)?;
            println!(
                "{}",
                project::add_to_editor(&project, arg(2)?, &kit)?
                    .path
                    .display()
            );
        }
        "--apply-preset" => {
            let (_, kit) = location()?;
            let project = project::BuiltProject::open(arg(1)?.into(), &kit)?;
            let values = presets::load(arg(2)?, &project.specs(&kit)?)?;
            println!(
                "{} settings updated",
                project::edit(&project.path, &kit, &values)?
            );
        }
        "--save-preset" => {
            let (_, kit) = location()?;
            let project = project::BuiltProject::open(arg(1)?.into(), &kit)?;
            let values = project.settings(&kit)?;
            println!(
                "{}",
                presets::save_new(
                    arg(2)?,
                    args.get(3)
                        .and_then(|v| v.to_str())
                        .unwrap_or(&project.title),
                    &values,
                    &kit,
                )?
                .path
                .display()
            );
        }
        "--bundle-preset" => {
            let file = arg(1)?;
            let kit = match presets::kit(file)? {
                Some(kit) => kit,
                None => location()?.1,
            };
            let preset = presets::import(
                file,
                arg(2)?,
                &kit,
                args.get(3).and_then(|value| value.to_str()),
            )?;
            println!("{}", preset.path.display());
        }
        "--import-lut" => {
            let lut = lut::import_cube(arg(2)?, arg(1)?)?;
            println!("{} ({}x{}x{})", lut.title, lut.size, lut.size, lut.size);
        }
        "--reset-lut" => {
            let lut = lut::write_identity(arg(1)?, lut::DEFAULT_LUT_SIZE)?;
            println!("{}", lut.title);
        }
        "--import-cursor" => {
            let info = cursor_art::import_cursor_artwork(arg(2)?, arg(1)?)?;
            println!("{} ({}x{})", info.title, info.width, info.height);
        }
        "--reset-cursor" => {
            cursor_art::write_placeholder(arg(1)?)?;
            println!("Reset cursor artwork");
        }
        "--export-web" => {
            let out_dir = arg(1)?.to_path_buf();
            let title = args
                .get(2)
                .and_then(|v| v.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Offline Web Clock")
                .to_owned();
            let values = args
                .get(3)
                .filter(|p| !p.is_empty() && *p != OsStr::new("-"))
                .map(|p| project::read_json(Path::new(p)))
                .transpose()?
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            let keyframes = args
                .get(4)
                .filter(|p| !p.is_empty() && *p != OsStr::new("-"))
                .map(|p| {
                    let raw = std::fs::read_to_string(Path::new(p))?;
                    let parsed: keyframes::KeyframeTimeline = serde_json::from_str(&raw)?;
                    anyhow::Ok(parsed)
                })
                .transpose()?;
            let local_asset = args
                .get(5)
                .filter(|p| !p.is_empty() && *p != OsStr::new("-"))
                .map(PathBuf::from);
            let result = web_export::export_web_wallpaper(
                &web_export::WebExportRequest {
                    title,
                    output_dir: out_dir,
                    values,
                    local_asset,
                    keyframes,
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        "--export-keyframes-scene" => {
            let kf_path = arg(1)?;
            let out_dir = arg(2)?;
            let raw = std::fs::read_to_string(kf_path)?;
            let parsed: keyframes::KeyframeTimeline = serde_json::from_str(&raw)?;
            let written = parsed.export_scene_scripts(out_dir)?;
            println!("{}", serde_json::to_string_pretty(&written)?);
        }
        "--weather-service" => weather::serve()?,
        "--stop-weather" => weather::turn_off()?,
        "--version" => println!("Wallpaper Creator {} (Rust)", env!("CARGO_PKG_VERSION")),
        "--help" | "-h" => println!("{HELP}"),
        other => bail!("Unknown command {other}. Run --help to see the commands."),
    }
    Ok(())
}

fn main() {
    support::record_crashes();
    let args: Vec<_> = env::args_os().skip(1).collect();
    let command = args.first().is_some_and(|arg| {
        arg != OsStr::new("--gui") && arg.as_encoded_bytes().starts_with(b"-")
    });
    if command {
        if let Err(error) = cli(&args) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    let files = args.iter().filter(|arg| *arg != OsStr::new("--gui")).map(PathBuf::from).collect();
    let result = location().and_then(|(base, kit)| ui::launch(base, kit, files));
    if let Err(error) = result {
        support::log("ERROR", &format!("{error:#}"));
        rfd::MessageDialog::new()
            .set_title("Wallpaper Creator")
            .set_description(format!("{error:#}"))
            .set_level(rfd::MessageLevel::Error)
            .show();
        std::process::exit(1);
    }
}
