//! Drives every screen of the app without a window. Set `TOUR_DIR` to also save screenshots.
//! `TOUR_THEME`, `TOUR_SIZE` and `TOUR_BASE` change how they look.
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::fs;

struct Tour {
    harness: Harness<'static, Creator>,
    out: Option<PathBuf>,
}

impl Tour {
    fn open(base: &Path, size: Vec2) -> Result<Self> {
        let presets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets");
        let kit = Arc::new(Kit::load(presets.join("control-resonant-1"))?);
        let base = base.to_owned();
        let out = std::env::var_os("TOUR_DIR").map(PathBuf::from);
        let builder = Harness::builder().with_size(size).with_max_steps(12);
        let builder = if out.is_some() {
            builder.with_pixels_per_point(1.5).wgpu()
        } else {
            builder
        };
        let harness = builder.build_eframe(move |cc| {
            theme::setup(&cc.egui_ctx, Some(&kit));
            if let Ok(name) = std::env::var("TOUR_THEME") {
                theme::select(&cc.egui_ctx, &name);
            }
            let mut app = Creator::with_engine(base.clone(), kit, None);
            app.preset_dir = presets;
            app.refresh_presets();
            app.output = base;
            app
        });
        Ok(Self { harness, out })
    }

    fn app(&mut self) -> &mut Creator {
        self.harness.state_mut()
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.harness.run_ok();
        }
    }

    /// Wait for the background job and any preview decoding to finish.
    fn wait(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.app().job.is_some() {
            assert!(Instant::now() < deadline, "Job timed out: {}", self.app().status);
            thread::sleep(Duration::from_millis(20));
            self.harness.step();
        }
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(30));
            self.harness.step();
        }
        self.settle();
        assert!(!self.app().error, "{}", self.app().status);
    }

    fn shot(&mut self, name: &str) {
        self.settle();
        if let Some(out) = &self.out {
            fs::create_dir_all(out).unwrap();
            let image = self.harness.render().unwrap();
            image.save(out.join(format!("{name}.png"))).unwrap();
        }
    }

    fn click(&mut self, label: &str) {
        self.harness
            .query_all_by_label(label)
            .next()
            .unwrap_or_else(|| panic!("Missing control {label}"))
            .click();
        self.settle();
    }
}

fn sample(path: &Path) -> Result<()> {
    let status = media::command("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("gradients=s=1280x720:r=30:d=4:c0=0x0b1026:c1=0x2a6f97:c2=0x9b5de5:c3=0x0b1026:nb_colors=4:type=radial:speed=0.01:seed=21,gblur=sigma=40")
        .args(["-f", "lavfi", "-i", "sine=frequency=220:duration=4"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(path)
        .status()?;
    anyhow::ensure!(status.success(), "FFmpeg could not create the sample clip.");
    Ok(())
}

/// `TOUR_BASE` picks the parent folder, so published screenshots show a neutral path.
fn scratch() -> Result<tempfile::TempDir> {
    Ok(match std::env::var_os("TOUR_BASE") {
        Some(base) => tempfile::Builder::new().prefix("Wallpapers ").rand_bytes(2).tempdir_in(base)?,
        None => tempfile::tempdir()?,
    })
}

fn start(temp: &Path) -> Result<(Tour, PathBuf)> {
    let clip = temp.join("Night drive.mp4");
    sample(&clip)?;
    // TOUR_SIZE=760x530 checks the smallest window.
    let size = std::env::var("TOUR_SIZE").ok().and_then(|size| {
        let (w, h) = size.split_once('x')?;
        Some(vec2(w.parse().ok()?, h.parse().ok()?))
    });
    let mut tour = Tour::open(temp, size.unwrap_or(vec2(1280., 850.)))?;
    if tour.out.is_some() {
        tour.shot("01-home");
        tour.wait(); // The look pictures load in the background.
    }
    tour.shot("01-home");
    let ctx = tour.harness.ctx.clone();
    tour.app().probe(clip.clone(), &ctx);
    tour.wait();
    assert!(tour.app().setup.is_some());
    Ok((tour, clip))
}

#[test]
fn setup_screens_open() -> Result<()> {
    let temp = scratch()?;
    let (mut tour, _) = start(temp.path())?;
    for (i, page) in studio::Page::ALL.into_iter().enumerate() {
        tour.app().setup.as_mut().unwrap().page = page;
        tour.settle();
        thread::sleep(Duration::from_millis(400));
        tour.shot(&format!("1{i}-setup"));
    }
    tour.app().setup.as_mut().unwrap().page = studio::Page::Wallpaper;
    tour.settle();
    tour.click("Edit wallpaper settings");
    tour.shot("20-settings");
    let open = tour.app().settings.as_ref().unwrap();
    let changed: Vec<_> = open
        .values
        .iter()
        .filter(|(key, value)| open.saved.get(*key) != Some(value))
        .map(|(key, value)| format!("{key}: {:?} -> {value}", open.saved.get(key)))
        .collect();
    assert!(!open.dirty(), "drawing the page must not edit it: {changed:?}");
    tour.click("Visual editor");
    thread::sleep(Duration::from_millis(1500));
    tour.shot("21-visual-editor");
    tour.click("Settings list");

    tour.app()
        .settings
        .as_mut()
        .unwrap()
        .values
        .insert("resonant_show_title".into(), json!("edited"));
    tour.settle();
    tour.click("Back");
    assert!(tour.app().settings.is_some(), "Back must ask before losing edits");
    tour.click("Keep editing");
    assert!(tour.app().ask_before_closing(), "closing must ask once");
    assert!(!tour.app().ask_before_closing(), "closing again must work");
    tour.settle();
    tour.click("Keep editing");
    tour.click("Back");
    tour.click("Discard");
    assert!(tour.app().settings.is_none());

    tour.app().displays.open = true;
    tour.shot("22-displays");
    Ok(())
}

#[test]
fn project_screens_open() -> Result<()> {
    let temp = scratch()?;
    let (mut tour, clip) = start(temp.path())?;
    let ctx = tour.harness.ctx.clone();
    tour.click("Build wallpaper");
    tour.shot("23-building");
    tour.wait();
    assert!(tour.app().project.is_some(), "{}", tour.app().status);
    tour.shot("30-project");
    tour.click("Edit project settings");
    tour.shot("31-project-settings");
    tour.click("Visual editor");
    tour.wait();
    tour.shot("32-project-visual-editor");
    tour.click("Settings list");
    tour.click("Back");
    tour.click("Diagnostics & cleanup");
    tour.shot("33-diagnostics");
    tour.click("Back");
    tour.click("Workshop Manager");
    tour.shot("34-workshop");
    tour.click("Back");
    tour.click("Library");
    let root = crate::project::library::canonical(temp.path())?;
    tour.app().library_add_root(root, &ctx)?;
    tour.wait();
    tour.shot("35-library");
    tour.click("Create");
    assert!(!tour.app().library.open);

    let second = temp.path().join("City rain.mp4");
    fs::copy(&clip, &second)?;
    tour.app().accept_drop(vec![clip, second], &ctx);
    tour.wait();
    assert!(tour.app().batch.open);
    tour.shot("36-batch");
    Ok(())
}

#[test]
fn new_screens_open_in_both_languages() -> Result<()> {
    let temp = scratch()?;
    let mut tour = Tour::open(temp.path(), vec2(1280., 850.))?;
    let ctx = tour.harness.ctx.clone();
    tour.app().ffmpeg_missing = true;
    tour.shot("40-ffmpeg");
    tour.app().ffmpeg_missing = false;

    let picture = temp.path().join("Hills.png");
    image::RgbImage::from_fn(640, 360, |x, y| image::Rgb([(x / 3) as u8, (y / 2) as u8, 90]))
        .save(&picture)?;
    tour.app().open_source(picture, &ctx);
    tour.shot("41-picture");
    tour.click("Continue");
    tour.wait();
    assert!(tour.app().setup.is_some(), "{}", tour.app().status);
    tour.click("Build wallpaper");
    tour.wait();
    tour.click("Videos, lyrics and depth");
    assert!(tour.app().extras.is_some(), "{}", tour.app().status);
    tour.shot("42-extras");
    tour.click("In turn");
    tour.click("Back");
    assert!(tour.app().extras.is_some(), "Back must ask before losing edits");
    tour.click("Save videos");
    tour.wait();
    tour.click("Back");
    assert!(tour.app().extras.is_none());
    tour.app().weather.open = true;
    tour.shot("43-weather");
    tour.app().weather.open = false;

    language::use_arabic(true);
    tour.shot("50-arabic-project");
    tour.app().weather.open = true;
    tour.shot("51-arabic-weather");
    tour.app().weather.open = false;
    let project = tour.app().project.clone().unwrap();
    tour.app().open_extras(&project);
    tour.shot("52-arabic-extras");
    tour.app().extras = None;
    tour.app().open_settings(Some(project), true, "", None);
    tour.shot("53-arabic-settings");
    language::use_arabic(false);
    Ok(())
}
