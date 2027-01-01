use super::*;
use crate::{
    media::performance as media_perf,
    project::performance as proj_perf,
};

/// Kit analysis reads many files, so it is kept until one of its inputs changes.
struct Analysis {
    kit: Arc<Kit>,
    overrides: Values,
    control: bool,
    tuning: proj_perf::Tuning,
    size: (u32, u32),
    effects: Vec<proj_perf::Effect>,
    memory: proj_perf::Memory,
    report: proj_perf::Compatibility,
}

impl Analysis {
    fn new(
        kit: &Arc<Kit>,
        overrides: &Values,
        control: bool,
        tuning: &proj_perf::Tuning,
        size: (u32, u32),
    ) -> Self {
        let effects = proj_perf::effects(kit, overrides, control, tuning, size);
        let passes = effects.iter().map(|effect| effect.full_frame_passes).sum();
        Self {
            kit: kit.clone(),
            overrides: overrides.clone(),
            control,
            tuning: tuning.clone(),
            size,
            memory: proj_perf::memory(kit, size, passes),
            report: proj_perf::check_kit(kit),
            effects,
        }
    }
}

#[derive(Default)]
pub(super) struct SetupState {
    analysis: Option<Analysis>,
    pub(super) stabilization: Option<String>,
    pub(super) compression: picture::CompressionControls,
    pub(super) undo: Vec<media_perf::UndoEntry>,
    pub(super) benchmark: Option<String>,
    pub(super) media_check: Option<proj_perf::Compatibility>,
    pub(super) media_check_error: Option<String>,
}

pub(super) struct ProjectTools {
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) compatibility: proj_perf::Compatibility,
    pub(super) cleanup: Result<proj_perf::Cleanup, String>,
    pub(super) confirm_cleanup: bool,
}

impl ProjectTools {
    pub(super) fn open(path: PathBuf, title: String) -> Self {
        let compatibility = proj_perf::check_project(&path);
        let cleanup = proj_perf::cleanup_plan(&path).map_err(|e| format!("{e:#}"));
        Self {
            path,
            title,
            compatibility,
            cleanup,
            confirm_cleanup: false,
        }
    }

    pub(super) fn refresh(&mut self) {
        self.compatibility = proj_perf::check_project(&self.path);
        self.cleanup = proj_perf::cleanup_plan(&self.path).map_err(|e| format!("{e:#}"));
        self.confirm_cleanup = false;
    }
}

fn format_mib(bytes: u64) -> String {
    format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
}

fn format_mb(bytes: u64) -> String {
    format!("{:.2} MB", bytes as f64 / 1_000_000.0)
}

fn cost_color(cost: &str) -> Color32 {
    match cost {
        "High" => pal().danger,
        "Medium" => pal().warning,
        "Low" => pal().accent,
        _ => pal().muted,
    }
}

pub(super) fn setup_page(
    ui: &mut Ui,
    setup: &mut Setup,
    kit: &Arc<Kit>,
    overrides: &Values,
    hardware: &Hardware,
) -> Option<SetupAction> {
    let mut pending_action = None;
    let prepared = setup.prepared();
    let size = prepared.output_size(&setup.source);
    let tuning = &setup.options.performance;
    let analysis = setup
        .perf
        .analysis
        .take()
        .filter(|known| {
            Arc::ptr_eq(&known.kit, kit)
                && known.size == size
                && known.control == setup.control
                && known.tuning == *tuning
                && known.overrides == *overrides
        })
        .unwrap_or_else(|| Analysis::new(kit, overrides, setup.control, tuning, size));
    let effects = &analysis.effects;
    let mem = &analysis.memory;

    // 14.01 Quality profiles
    section(ui, "Quality profile");
    ui.horizontal_wrapped(|ui| {
        for quality in proj_perf::Quality::ALL {
            ui.selectable_value(
                &mut setup.options.performance.quality,
                quality,
                quality.label(),
            );
        }
    });
    let (blur_scale, blur_cap) = setup.options.performance.blur();
    muted(
        ui,
        format!(
            "Particles: {:.0}% of base   ·   Depth blur: {blur_scale:.2}× radius, {blur_cap} samples max. Derived from base kit values; disabled effects stay off.",
            setup.options.performance.particle() * 100.0
        ),
    );
    if setup.options.performance.reduce_particles || setup.options.performance.reduce_blur {
        ui.horizontal_wrapped(|ui| {
            if setup.options.performance.reduce_particles
                && ui.small_button(t("Restore particle rate")).clicked()
            {
                setup.options.performance.reduce_particles = false;
            }
            if setup.options.performance.reduce_blur
                && ui.small_button(t("Restore blur cap")).clicked()
            {
                setup.options.performance.reduce_blur = false;
            }
        });
    }

    // 14.02 Texture memory estimate
    ui.separator();
    section(ui, "Texture memory estimate");
    muted(
        ui,
        "Separated from on-disk file size and runtime rendering performance.",
    );
    Grid::new("perf-memory")
        .num_columns(2)
        .spacing(vec2(14.0, 4.0))
        .show(ui, |ui| {
            ui.label(t("Decoded textures"));
            ui.strong(format_mib(mem.textures));
            ui.end_row();

            ui.label(t("Mip levels, if generated"));
            ui.label(format!("+{}", format_mib(mem.full_mip_chains)));
            ui.end_row();

            ui.label(format!(
                "Full-screen effect passes ({} at {} × {})",
                mem.render_target_passes, size.0, size.1
            ));
            ui.label(format!("≈ {}", format_mib(mem.render_targets)))
                .on_hover_text(tip("Assumes one RGBA8 target per pass. Wallpaper Engine may reuse targets."));
            ui.end_row();

            ui.label(t("Video buffers and other formats"));
            muted(
                ui,
                match mem.unknown {
                    0 => "Not measured".into(),
                    1 => "Not measured (1 texture file)".into(),
                    count => format!("Not measured ({count} texture files)"),
                },
            );
            ui.end_row();
        });

    // 14.03 Effect indicators
    ui.separator();
    section(ui, "Effect cost indicators");
    muted(
        ui,
        "Approximate cost from full-frame passes, render scale, blur samples and particle ceilings.",
    );
    if effects.is_empty() {
        muted(ui, "No configurable effects detected in this kit.");
    } else {
        let (active, off): (Vec<_>, Vec<_>) =
            effects.iter().partition(|effect| effect.score > 0.0);
        let list = |ui: &mut Ui, id: &str, effects: &[&proj_perf::Effect]| {
            Grid::new(id)
                .num_columns(2)
                .spacing(vec2(14.0, 2.0))
                .show(ui, |ui| {
                    for effect in effects {
                        let cost = effect.cost();
                        ui.colored_label(cost_color(cost), RichText::new(cost).strong());
                        ui.label(&effect.name).on_hover_text(&effect.factors);
                        ui.end_row();
                    }
                });
        };
        list(ui, "effects-on", &active);
        if !off.is_empty() {
            egui::CollapsingHeader::new(format!("Turned off ({})", off.len()))
                .show(ui, |ui| list(ui, "effects-off", &off));
        }
    }

    // 14.04 Optimization suggestions
    ui.separator();
    section(ui, "Optimization suggestions");
    let can_resize = setup.options.codec != Codec::Copy;
    let suggestions = proj_perf::suggestions(effects, &setup.options.performance, size, can_resize);
    if suggestions.is_empty() {
        muted(ui, "No additional effect optimizations proposed for the current settings.");
    } else {
        muted(ui, "Inspect each proposed change before accepting. Original values stay untouched until accepted.");
        for (idx, item) in suggestions.iter().enumerate() {
            Frame::new()
                .fill(pal().background)
                .corner_radius(6)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&item.title);
                        muted(ui, format!("({})", item.effect));
                    });
                    muted(ui, format!("Current: {}   →   Proposed: {}", item.current, item.proposed));
                    if ui
                        .push_id(("accept-opt", idx), |ui| ui.button(t("Accept change")).clicked())
                        .inner
                    {
                        let entry = media_perf::apply_optimization(&mut setup.options, &item.action);
                        setup.perf.undo.push(entry);
                    }
                });
        }
    }
    if let Some(last) = setup.perf.undo.last()
        && ui.button(format!("Undo last change ({})", last.label())).clicked()
        && let Some(entry) = setup.perf.undo.pop()
    {
        media_perf::undo_change(&mut setup.options, entry);
    }

    // 14.05 Size optimizer
    ui.separator();
    section(ui, "Size optimizer");
    optional_u32(
        ui,
        "mp4-budget",
        "MP4 size budget (MB)",
        &mut setup.options.mp4_budget_mb,
        500,
        10..=2147,
    );
    let budget_bytes = media_perf::mp4_byte_limit(setup.options.mp4_budget_mb,
        prepared.target_size_mb.map(|mb| (mb * 1e6).round() as u64));
    let mp4_mb = prepared.estimate_mb(&setup.source);
    let flac_mb = media_perf::estimate_flac_mb(&prepared, &setup.source, kit.has_audio_layer());
    let kit_mb = mem.kit_disk_bytes as f64 / 1_000_000.0;
    Grid::new("size-breakdown")
        .num_columns(2)
        .spacing(vec2(14.0, 4.0))
        .show(ui, |ui| {
            ui.label(t("MP4 video estimate / budget"));
            let mp4_text = mp4_mb.map_or_else(
                || format!("Unknown / {:.3} MB max", budget_bytes as f64 / 1e6),
                |mb| format!("≈ {mb:.3} MB / {:.3} MB max", budget_bytes as f64 / 1e6),
            );
            let over = mp4_mb.is_some_and(|mb| mb * 1_000_000.0 > budget_bytes as f64);
            if over {
                ui.colored_label(pal().danger, mp4_text);
            } else {
                ui.strong(mp4_text);
            }
            ui.end_row();

            ui.label(t("Lossless audio layer (FLAC)"));
            ui.label(flac_mb.map_or_else(
                || "None".into(),
                |mb| format!("≈ {mb:.1} MB (estimate)"),
            ));
            ui.end_row();

            ui.label(t("Kit assets on disk"));
            ui.label(format_mb(mem.kit_disk_bytes));
            ui.end_row();

            if let Some(mp4) = mp4_mb {
                ui.label(t("Estimated total project size"));
                ui.strong(format!("≈ {:.1} MB", mp4 + flac_mb.unwrap_or(0.0) + kit_mb));
                ui.end_row();
            }
        });
    let proposals = media_perf::size_proposals(&prepared, &setup.source, budget_bytes);
    if proposals.target_bitrate_kbps.is_some()
        || proposals.shorter_trim_end.is_some()
        || proposals.smaller_output.is_some()
    {
        muted(ui, "Proposed size adjustments for the active MP4 budget:");
        ui.horizontal_wrapped(|ui| {
            if let Some(kbps) = proposals.target_bitrate_kbps
                && ui.button(format!("Apply target bitrate ({kbps} kbps)")).clicked()
            {
                let entry = media_perf::apply_target_bitrate(&mut setup.options, kbps);
                setup.perf.undo.push(entry);
            }
            if let Some(end) = proposals.shorter_trim_end
                && ui.button(format!("Apply shorter trim (end {end:.2} s)")).clicked()
            {
                let entry = media_perf::apply_trim_end(&mut setup.options, end);
                setup.perf.undo.push(entry);
            }
            if let Some((w, h)) = proposals.smaller_output
                && ui.button(format!("Apply smaller output ({w} × {h})")).clicked()
            {
                let entry = media_perf::apply_optimization(
                    &mut setup.options,
                    &proj_perf::OptimizationAction::SmallerOutput { width: w, height: h },
                );
                setup.perf.undo.push(entry);
            }
        });
    }

    // 14.07 Benchmark mode
    ui.separator();
    section(ui, "Benchmark mode");
    muted(
        ui,
        "Repeatable Creator FFmpeg still-preview timing at fixed 200 ms source intervals. Separate from Wallpaper Engine runtime FPS.",
    );
    if ui.button(t("Run preview benchmark")).clicked() {
        let active_effects: Vec<String> = effects
            .iter()
            .filter(|e| e.score > 0.0)
            .map(|e| format!("{} ({})", e.name, e.cost()))
            .collect();
        pending_action = Some(SetupAction::Benchmark(active_effects));
    }
    if let Some(report) = &setup.perf.benchmark {
        Frame::new()
            .fill(pal().background)
            .corner_radius(6)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.monospace(report);
            });
    }

    // 14.08 Compatibility checker
    ui.separator();
    section(ui, "Compatibility checker");
    if ui.button(t("Check encoders & filters")).clicked() {
        pending_action = Some(SetupAction::CheckMedia);
    }
    if let Some(err) = &setup.perf.media_check_error {
        ui.colored_label(pal().danger, format!("Check failed: {err}"));
    }
    let mut errors = analysis.report.errors.clone();
    let mut warnings = analysis.report.warnings.clone();
    if let Err(err) = prepared.validate(&setup.source) {
        errors.push(format!("Export settings: {err:#}"));
    }
    if setup.options.codec != Codec::Copy
        && setup.options.device != Device::Cpu
        && !media::is_supported(hardware, setup.options.device, setup.options.codec, setup.options.ten_bit)
    {
        warnings.push("Selected hardware encoder was not detected as usable.".into());
    }
    if let Some(media_report) = &setup.perf.media_check {
        for e in &media_report.errors {
            if !errors.contains(e) {
                errors.push(e.clone());
            }
        }
        for w in &media_report.warnings {
            if !warnings.contains(w) {
                warnings.push(w.clone());
            }
        }
    }
    if errors.is_empty() && warnings.is_empty() {
        ui.colored_label(pal().accent, t("No fatal errors or warnings detected."));
    }
    for error in &errors {
        ui.colored_label(pal().danger, format!("Error: {error}"));
    }
    for warning in &warnings {
        ui.colored_label(pal().warning, format!("Note: {warning}"));
    }
    if !warnings.is_empty() && setup.options.device != Device::Cpu
        && ui.small_button(t("Switch to CPU encoding")).clicked() {
            setup.options.device = Device::Cpu;
        }
    setup.perf.analysis = Some(analysis);

    pending_action
}

pub(super) enum SetupAction {
    Benchmark(Vec<String>),
    CheckMedia,
}

impl Creator {
    pub(super) fn project_tools_ui(&mut self, ui: &mut Ui, ctx: &egui::Context, mut tools: ProjectTools) {
        let mut close = false;
        let mut start_relink = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Back")).clicked() {
                close = true;
            }
            if ui.button(t("Re-scan project")).clicked() {
                tools.refresh();
            }
        });
        if close {
            return;
        }
        ui.separator();
        muted(ui, shown(&tools.path));
        ui.add_space(8.0);

        // 14.08 Project compatibility checker
        card(ui, |ui| {
            section(ui, "Compatibility checker");
            if tools.compatibility.errors.is_empty() {
                ui.colored_label(pal().accent, t("No fatal project errors found."));
            } else {
                for err in &tools.compatibility.errors {
                    ui.colored_label(pal().danger, format!("Error: {err}"));
                }
                if ui.button(t("Relink missing assets…")).clicked() {
                    start_relink = true;
                }
            }
            for warn in &tools.compatibility.warnings {
                ui.colored_label(pal().warning, format!("Note: {warn}"));
            }
        });
        if start_relink {
            let path = tools.path.clone();
            self.start_relink(path, ctx);
            return;
        }

        ui.add_space(8.0);

        // 14.06 Asset cleanup
        card(ui, |ui| {
            section(ui, "Unused asset cleanup (staged copy)");
            muted(
                ui,
                "Scans references conservatively and writes a new cleaned copy. Original project files, credits, shared dependencies and unknown dynamic references are preserved.",
            );
            match &tools.cleanup {
                Err(err) => {
                    ui.colored_label(pal().danger, format!("Scan failed: {err}"));
                }
                Ok(plan) if plan.limited => {
                    ui.colored_label(
                        pal().warning,
                        t("Automatic cleanup is paused for this project because it contains scripts, packed .tex files, linked paths, or unverified dynamic references."),
                    );
                }
                Ok(plan) if plan.files.is_empty() => {
                    ui.colored_label(pal().accent, t("No safe unused texture candidates found."));
                }
                Ok(plan) => {
                    ui.strong(format!(
                        "{} unused texture candidate(s) · estimated {} saved",
                        plan.files.len(),
                        format_mb(plan.bytes())
                    ));
                    for (name, bytes) in &plan.files {
                        muted(ui, format!("• {name} ({})", format_mb(*bytes)));
                    }
                    ui.checkbox(
                        &mut tools.confirm_cleanup,
                        t("Confirm removing these files in a new staged copy (original stays untouched)"),
                    );
                    if ui
                        .add_enabled(
                            tools.confirm_cleanup,
                            egui::Button::new(t("Create cleaned copy…")),
                        )
                        .clicked()
                        && let Some(dest) = FileDialog::new()
                            .set_title("Choose destination folder for cleaned copy")
                            .pick_folder()
                    {
                        match proj_perf::cleaned_copy(&tools.path, &dest, plan) {
                            Ok(copy) => {
                                self.say(format!(
                                    "Cleaned copy saved to {} (estimated {} saved).",
                                    copy.parent().unwrap().display(),
                                    format_mb(plan.bytes())
                                ));
                                tools.confirm_cleanup = false;
                            }
                            Err(err) => self.fail(err),
                        }
                    }
                }
            }
        });

        self.project_tools = Some(tools);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn performance_center_ui_renders_setup_and_project_diagnostics() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let kit = Arc::new(Kit::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"),
        )?);
        let mut creator = Creator::with_engine(temp.path().to_owned(), kit.clone(), None);
        let mut source = Source::default();
        source.video.width = 2560;
        source.video.height = 1440;
        source.seconds = Some(20.0);
        let mut setup = Setup {
            path: temp.path().join("demo.mp4"),
            source,
            options: Encode {
                title: "Perf Demo".into(),
                width: Some(2560),
                height: Some(1440),
                ..Default::default()
            },
            preview: None,
            comparison: Default::default(),
            looping: Default::default(),
            framing: Default::default(),
            perf: Default::default(),
            previous_codec: Codec::Auto,
            page: studio::Page::Performance,
            folder: temp.path().to_owned(),
            control: true,
            apply: false,
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = creator.workspace(ui, ctx, &mut setup);
            });
        });

        let proj = temp.path().join("proj");
        std::fs::create_dir(&proj)?;
        project::write_json(
            &proj.join("project.json"),
            &json!({ "title": "Diag", "type": "scene", "file": "scene.json", "general": { "properties": {} } }),
        )?;
        project::write_json(&proj.join("scene.json"), &json!({ "objects": [] }))?;
        let tools = ProjectTools::open(proj.join("project.json"), "Diag".into());
        let mut tools = Some(tools);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                creator.project_tools_ui(ui, ctx, tools.take().unwrap());
            });
        });
        assert!(creator.project_tools.is_some());
        Ok(())
    }
}
