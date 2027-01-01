use super::*;
use egui::{Pos2, Rect, Sense, Shape, Stroke, UiBuilder, pos2};

#[derive(Default, Copy, Clone, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    Video,
    Encoder,
    Color,
    Picture,
    Audio,
    Thumbnail,
    Wallpaper,
    Performance,
    Presets,
}

use Page::{Audio as AudioPage, Color, Encoder, Performance, Picture, Presets, Thumbnail, Video, Wallpaper};

const ITEMS: [(Page, &str); 9] = [
    (Video, "Video"),
    (Encoder, "Encoder"),
    (Color, "Color"),
    (Picture, "Picture"),
    (AudioPage, "Audio"),
    (Thumbnail, "Thumbnail"),
    (Wallpaper, "Wallpaper"),
    (Performance, "Performance"),
    (Presets, "Presets"),
];

#[cfg(test)]
impl Page {
    pub(super) const ALL: [Self; 9] = [
        Video, Encoder, Color, Picture, AudioPage, Thumbnail, Wallpaper, Performance, Presets,
    ];
}

fn eyebrow(ui: &mut Ui, label: &str) {
    ui.label(
        RichText::new(t(label))
            .size(11.0)
            .strong()
            .color(pal().muted)
            .extra_letter_spacing(1.3),
    );
}

pub(super) fn brand(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(42., 42.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 11, pal().accent);
    let at = |x, y| r.min + vec2(x, y);
    p.circle_filled(at(28., 12.), 3.8, pal().background);
    p.add(Shape::line(
        vec![at(7., 28.), at(16., 15.), at(26., 29.)],
        Stroke::new(3.2_f32, pal().background),
    ));
    p.add(Shape::line(
        vec![at(22., 25.), at(28., 20.), at(35., 29.)],
        Stroke::new(3.2_f32, pal().background),
    ));
}

fn glyph(p: &egui::Painter, origin: Pos2, page: Page, color: Color32) {
    let st = Stroke::new(1.55_f32, color);
    let pt = |x, y| origin + vec2(x, y);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|&(x, y)| pt(x, y)).collect(),
            st,
        ));
    };
    let frame = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(pt(x, y), vec2(w, h)),
            2,
            st,
            egui::StrokeKind::Middle,
        );
    };
    match page {
        Video => {
            frame(1., 4., 12., 12.);
            line(&[(13., 8.), (19., 5.), (19., 15.), (13., 12.)]);
        }
        Encoder => {
            frame(4., 4., 12., 12.);
            frame(8., 8., 4., 4.);
            for i in [7., 13.] {
                for (a, b) in [(1., 4.), (16., 19.)] {
                    line(&[(i, a), (i, b)]);
                    line(&[(a, i), (b, i)]);
                }
            }
        }
        Color => {
            for (x, y) in [(10., 6.), (6., 13.), (14., 13.)] {
                p.circle_stroke(pt(x, y), 4.6, st);
            }
        }
        Picture => {
            for (x, y) in [(4., 7.), (10., 13.), (16., 6.)] {
                line(&[(x, 2.), (x, y - 2.)]);
                line(&[(x, y + 2.), (x, 18.)]);
                p.circle_stroke(pt(x, y), 2., st);
            }
        }
        AudioPage => {
            for (x, h) in [(2., 2.), (6., 5.), (10., 8.), (14., 4.), (18., 2.)] {
                line(&[(x, 10. - h), (x, 10. + h)]);
            }
        }
        Thumbnail => {
            frame(1., 3., 18., 14.);
            p.circle_filled(pt(14., 7.), 1.8, color);
            line(&[(1., 14.), (7., 8.), (15., 17.)]);
        }
        Wallpaper => {
            frame(1., 2., 18., 13.);
            line(&[(10., 15.), (10., 18.)]);
            line(&[(6., 18.), (14., 18.)]);
        }
        Performance => {
            p.circle_stroke(pt(10., 11.), 7.5, st);
            line(&[(10., 11.), (14.5, 6.5)]);
            line(&[(5., 16.), (15., 16.)]);
        }
        Presets => {
            line(&[(1., 6.), (10., 1.5), (19., 6.), (10., 10.5), (1., 6.)]);
            for y in [10., 14.] {
                line(&[(1., y), (10., y + 4.5), (19., y)]);
            }
        }
    }
}

fn navigation(ui: &mut Ui, current: &mut Page, vertical: bool) {
    let item = |ui: &mut Ui, page: Page, label: &str, current: &mut Page| {
        if !vertical {
            ui.selectable_value(current, page, t(label));
            return;
        }
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 37.), Sense::click());
        if resp.clicked() {
            *current = page;
        }
        let selected = *current == page;
        let ink = if selected {
            pal().accent
        } else if resp.hovered() {
            pal().ink
        } else {
            pal().muted
        };
        if selected || resp.hovered() {
            ui.painter().rect_filled(
                r,
                7,
                if selected {
                    theme::selected_fill()
                } else {
                    pal().edge
                },
            );
        }
        if selected {
            ui.painter().rect_filled(
                Rect::from_center_size(pos2(r.left() + 1., r.center().y), vec2(3., 19.)),
                2,
                pal().accent,
            );
        }
        glyph(ui.painter(), r.left_center() + vec2(12., -10.), page, ink);
        ui.painter().text(
            r.left_center() + vec2(43., 0.),
            egui::Align2::LEFT_CENTER,
            t(label),
            egui::FontId::proportional(14.5),
            ink,
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    };
    if vertical {
        ui.spacing_mut().item_spacing.y = 4.;
        for (page, label) in ITEMS {
            if page == Video {
                eyebrow(ui, "EXPORT");
                ui.add_space(5.);
            }
            if page == Thumbnail {
                ui.add_space(15.);
                eyebrow(ui, "PROJECT");
                ui.add_space(5.);
            }
            item(ui, page, label, current);
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = vec2(8., 6.);
            ui.spacing_mut().item_spacing.x = 3.;
            for (page, label) in ITEMS {
                item(ui, page, label, current);
            }
        });
    }
}

fn pane(ui: &mut Ui, area: Rect, id: impl std::hash::Hash, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(area)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(area));
            ui.painter().rect_filled(area, 12, pal().surface);
            ui.painter()
                .rect_stroke(area, 12, Stroke::new(1_f32, pal().edge), egui::StrokeKind::Inside);
            let content = area.shrink(14.);
            ui.scope_builder(UiBuilder::new().max_rect(content), add);
        },
    );
}

fn scroll(ui: &mut Ui, id: impl std::hash::Hash, add: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 10.).max(40.));
            add(ui);
        });
}

fn source_line(ui: &mut Ui, s: &Setup) {
    let v = &s.source.video;
    let name = s.path.file_name().unwrap_or_default().to_string_lossy();
    ui.horizontal(|ui| {
        eyebrow(ui, "SOURCE");
        ui.add(egui::Label::new(RichText::new(name).strong()).truncate())
            .on_hover_text(s.path.display().to_string());
    });
    let mut parts = vec![
        format!("{} × {}", v.width, v.height),
        v.codec_name.to_uppercase(),
    ];
    if !v.profile.is_empty() {
        parts.push(v.profile.clone());
    }
    if !v.pix_fmt.is_empty() {
        parts.push(v.pix_fmt.clone());
    }
    if let Some(fps) = v.fps() {
        parts.push(format!("{fps:.2} fps"));
    }
    if let Some(sec) = s.source.seconds {
        parts.push(format!("{sec:.2} s"));
    }
    if v.rotation() != 0 {
        parts.push(format!("{}° rotation", v.rotation()));
    }
    muted(ui, parts.join("   ·   "));
}

fn stat(ui: &mut Ui, key: &str, val: String) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(t(key)).size(13.).color(pal().muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(&val).size(13.5)).truncate())
                .on_hover_text(val);
        });
    });
}

impl Creator {
    pub(super) fn workspace(&mut self, ui: &mut Ui, ctx: &egui::Context, setup: &mut Setup) -> Option<bool> {
        let mut action = None;
        let mut perf_action = None;
        let mut compression_sample = None;
        let mut upscale = None;
        let width = ui.available_width().min(1520.);
        let left = ui.cursor().min.x + (ui.available_width() - width) / 2.;
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(pos2(left,ui.cursor().min.y),vec2(width,ui.available_height()))),|ui|{
            source_line(ui,setup);
            let wide=width>=1050.;
            if !wide{navigation(ui,&mut setup.page,false);}
            ui.add_space(3.);
            let mut r=ui.available_rect_before_wrap();
            if wide{
                let end=r.min.x+168.;
                pane(ui,Rect::from_min_max(r.min,pos2(end,r.bottom())),"navigation",|ui|scroll(ui,"nav-scroll",|ui|navigation(ui,&mut setup.page,true)));
                r.min.x=end+14.;
            }
            let side=(width*0.306).clamp(265.,414.);
            let split=r.right()-side;
            pane(ui,Rect::from_min_max(r.min,pos2(split-14.,r.bottom())),"controls",|ui|{
                scroll(ui,setup.page,|ui|{
                    ui.spacing_mut().slider_width=(ui.available_width()-228.).clamp(115.,290.);
                    if setup.page!=Picture {setup.comparison=Default::default();}
                    if setup.page!=Video {setup.looping=Default::default();}
                    let o=&mut setup.options;
                    if o.codec==Codec::Copy && matches!(setup.page,Encoder|Picture|Color){
                        section(ui,"Native video");
                        muted(ui,"This mode preserves the original video stream. Switch to encoding to change these settings.");
                        if ui.button(t("Encode & adjust")).clicked(){o.codec=setup.previous_codec;}
                        return;
                    }
                    match setup.page {
                        Video=>{
                            section(ui,"Video encoding");
                            picture::encoding(ui,o,&setup.source,&mut setup.previous_codec,&self.hardware);
                            if o.codec!=Codec::Copy {
                                o.sync_encoder();
                                delivery::quality(ui,o,&setup.source);
                                ui.separator();
                                picture::dimensions(ui,o,&setup.source);
                                picture::framing(ui,o,&setup.source,&setup.path,&mut setup.framing);
                                ui.separator();
                                picture::loops(ui,o,&setup.source,&setup.path,&mut setup.looping);
                            }
                            ui.separator();
                            delivery::package(ui,o);
                        }
                        Encoder=>{
                            delivery::encoder(ui,o);
                            delivery::package(ui,o);
                            compression_sample = setup.perf.compression.show(ui,o,&setup.source);
                        }
                        Color=>delivery::color(ui,o,&setup.source),
                        Picture=>{
                            picture::stabilization(ui,o,setup.perf.stabilization.as_deref());
                            picture::enhancements(ui,o,&setup.source,&setup.path,&mut setup.comparison);
                            upscale = assist::upscaling(ui,setup,&mut self.detail);
                        }
                        AudioPage=>delivery::audio(ui,setup,self.next_kit(setup.control).has_audio_layer()),
                        Thumbnail=>thumbnail_picker(ui,setup),
                        Wallpaper=>{
                            section(ui,"Wallpaper settings");
                            ui.horizontal_wrapped(|ui| {
                                ui.selectable_value(&mut setup.control, true, t("Styled"));
                                ui.selectable_value(&mut setup.control, false, t("Plain"));
                            });
                            if self.preset_picker(ui,"video-preset",false){self.load_next_preset(setup.control);}
                            self.active_kit(ui,setup.control);
                            if ui.button(t("Edit wallpaper settings")).clicked(){self.open_settings(None,setup.control,&setup.options.title,Some(setup));}
                            ui.separator();
                            section(ui,"Save location");
                            self.destination(ui,setup);
                            if self.editor_root.as_ref().is_some_and(|root|!project::same_folder(&setup.folder,root)){
                                muted(ui,"Use Add to editor after building to copy this export into Wallpaper Engine.");
                            }
                        }
                        Performance=>{
                            let kit = self.next_kit(setup.control);
                            let overrides = self.drafts[usize::from(setup.control)].clone();
                            perf_action = performance::setup_page(ui, setup, kit, &overrides, &self.hardware);
                        }
                        Presets=>self.creation_picker(ui,Some(setup)),
                    }
                });
            });
            pane(ui,Rect::from_min_max(pos2(split,r.top()),r.max),"summary",|ui|{
                let mut summary=ui.available_rect_before_wrap();
                summary.max.y-=54.;
                ui.scope_builder(UiBuilder::new().max_rect(summary),|ui|{
                    scroll(ui,"summary-scroll",|ui|{
                        ui.horizontal(|ui|{
                            eyebrow(ui,"OUTPUT");
                            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                                if ui.small_button(t("Edit thumbnail")).clicked(){setup.page=Thumbnail;}
                            });
                        });
                        let h=(ui.available_width()*0.5625).clamp(125.,232.);
                        Frame::new().fill(pal().background).corner_radius(8).inner_margin(6).show(ui,|ui|{
                            if setup.options.thumbnail_mode==ThumbnailMode::Custom && setup.options.thumbnail_image.is_none(){
                                ui.set_min_size(vec2(ui.available_width(),h));
                                ui.centered_and_justified(|ui|muted(ui,"Choose a custom image"));
                            }else{
                                ui.spacing_mut().slider_width=104.;
                                thumbnail_preview(ui,setup,h);
                            }
                        });
                        ui.add_space(3.);
                        ui.label(t("Project name"));
                        ui.add(theme::field(&mut setup.options.title).char_limit(120).desired_width(f32::INFINITY));
                        let opts=setup.prepared();
                        let source=&setup.source;
                        let (w,h)=opts.output_size(source);
                        let fps=opts.fps.or_else(|| source.video.fps().map(|fps| {
                            if opts.looping.mode == media::looping::LoopMode::Off { fps * opts.playback_rate() } else { fps }
                        })).map_or(String::new(), |n|format!("  ·  {n:.2} fps"));
                        let codec=match opts.codec{Codec::Copy=>format!("{} · native",source.video.codec_name.to_uppercase()),Codec::Auto|Codec::H264=>"H.264".into(),Codec::Hevc=>"HEVC".into(),Codec::Av1=>"AV1".into()};
                        ui.separator();
                        ui.strong(format!("{w} × {h}{fps}"));
                        ui.scope(|ui|{
                            ui.spacing_mut().item_spacing.y=4.;
                            stat(ui,"Format",format!("MP4  /  {codec}"));
                            if let Ok(Some(plan))=media::looping::LoopPlan::new(&opts,source){
                                stat(ui,"Loop duration",format!("{:.3} s",plan.duration()));
                            }else if opts.retimed() && let Some(seconds)=opts.clip_length(source){
                                stat(ui,"Output duration",format!("{seconds:.3} s"));
                            }
                            if opts.codec!=Codec::Copy {
                                stat(ui,"Encoder",opts.device.label().into());
                                stat(ui,"Color",format!("{}  ·  {}-bit",if opts.color.space==media::color::Space::Source{"Source"}else{opts.color.space.label()},if opts.ten_bit{10}else{8}));
                            }
                            stat(ui,"Audio",if source.audio.is_empty(){"No track".into()}else{opts.audio.label().into()});
                            if let Some(size)=opts.estimate_mb(source){
                                stat(ui,"Estimated MP4",format!("≈ {size:.3} MB"));
                                let budget = opts.mp4_budget_mb.filter(|mb| *mb > 0).map(f64::from)
                                    .into_iter().chain(opts.target_size_mb).fold(media::MAX_TEXTURE as f64 / 1e6, f64::min);
                                if size>budget{
                                    ui.colored_label(pal().danger, if size > media::MAX_TEXTURE as f64 / 1e6 {
                                        "May exceed the 2 GB MP4 texture limit.".to_string()
                                    } else {
                                        format!("May exceed the {:.3} MB MP4 budget.", budget)
                                    });
                                    if ui.link(t("Open Performance & Size optimizer")).clicked() {
                                        setup.page = Performance;
                                    }
                                }
                            }
                            stat(ui, "Quality profile", opts.performance.quality.label().into());
                        });
                        if let Err(e)=opts.validate(source){ui.colored_label(pal().danger,e.to_string());}
                        ui.separator();
                        eyebrow(ui,"DESTINATION");
                        self.destination(ui,setup);
                        let name=self.creations.active.as_deref().unwrap_or("Manual setup");
                        if ui.link(format!("Preset  ·  {name}")).clicked(){setup.page=Presets;}
                    });
                });
                let actions=Rect::from_min_max(pos2(summary.left(),summary.bottom()+12.),pos2(summary.right(),summary.bottom()+54.));
                ui.scope_builder(UiBuilder::new().max_rect(actions).layout(Layout::left_to_right(Align::Center)),|ui|{
                    if ui.add_sized([74.,40.],egui::Button::new(t("Cancel"))).clicked(){action=Some(false);}
                    if ui.add_sized([ui.available_width(),40.],egui::Button::new(RichText::new(t("Build wallpaper")).family(theme::semibold()).color(pal().on_accent)).fill(pal().accent)).clicked(){action=Some(true);}
                });
            });
        });
        if let Some(upscale) = upscale {
            self.upscale(upscale, setup, ctx);
        }
        if let Some(sample) = compression_sample {
            let input = setup.path.clone();
            let options = setup.prepared();
            let source = setup.source.clone();
            self.spawn("Comparing compression", move |cancel, sender, ui| {
                let result = media::compression::compare(&input, &source, &options, sample, cancel, |text, fraction| {
                    let _ = sender.send(Event::Progress(text.into(), fraction));
                    ui.request_repaint();
                })?;
                Ok(Event::Compression(Box::new(crate::preview::CompressionPlayback::new(result))))
            }, ctx);
        }
        if let Some(perf_action) = perf_action {
            match perf_action {
                performance::SetupAction::Benchmark(effects) => {
                    let input = setup.path.clone();
                    let options = setup.prepared();
                    let source = setup.source.clone();
                    self.spawn("Running Creator preview benchmark", move |cancel, _, _| {
                        let report = media::performance::benchmark(&input, &options, &source, &effects, cancel)?;
                        Ok(Event::Benchmark(report))
                    }, ctx);
                }
                performance::SetupAction::CheckMedia => {
                    let options = setup.prepared();
                    let source = setup.source.clone();
                    let hardware = self.hardware.clone();
                    let lossless = self.next_kit(setup.control).has_audio_layer();
                    self.spawn("Checking FFmpeg encoders and filters", move |cancel, _, _| {
                        let result = media::performance::check_media(&options, &source, &hardware, lossless, cancel)
                            .map_err(|e| format!("{e:#}"));
                        Ok(Event::Compatibility(result))
                    }, ctx);
                }
            }
        }
        action
    }

    fn destination(&mut self, ui: &mut Ui, s: &mut Setup) {
        let path = s.folder.display().to_string();
        ui.add(egui::Label::new(RichText::new(&path).color(pal().muted).size(13.)).truncate())
            .on_hover_text(path);
        if ui.button(t("Change folder")).clicked()
            && let Some(folder) = self.choose_folder(&s.folder)
        {
            s.folder = folder;
        }
        if self.engine.is_some() {
            ui.checkbox(&mut s.apply, t("Apply after building"));
            if s.apply {
                self.displays.picker(ui, ui.id().with("apply-target"));
            }
        }
    }
}

// A scalable illustration for the empty drop target, drawn in logical points.
pub(super) fn landscape(ui: &mut Ui, highlight: bool) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            (ui.available_width() * 0.38).clamp(150., 232.),
        ),
        Sense::click(),
    );
    let p = ui.painter().with_clip_rect(r);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    let mut sky = egui::Mesh::default();
    for (pos, c) in [
        (at(0., 0.), [26, 45, 77]),
        (at(1., 0.), [22, 45, 72]),
        (at(1., 1.), [49, 160, 163]),
        (at(0., 1.), [70, 105, 155]),
    ] {
        sky.colored_vertex(pos, Color32::from_rgb(c[0], c[1], c[2]));
    }
    sky.add_triangle(0, 1, 2);
    sky.add_triangle(0, 2, 3);
    p.add(Shape::mesh(sky));
    for n in 0..54 {
        let x = ((n * 79 + 23) % 157) as f32 / 157.;
        let y = ((n * n * 31 + 12) % 107) as f32 / 208.;
        p.circle_filled(
            at(x, y),
            if n % 9 == 0 { 1.25 } else { 0.65 },
            Color32::from_white_alpha(135),
        );
    }
    for i in (0..5).rev() {
        p.circle_filled(
            at(0.7, 0.42),
            28. + i as f32 * 11.,
            if i == 0 {
                Color32::from_rgb(179, 251, 232)
            } else {
                Color32::from_white_alpha(9)
            },
        );
    }
    for (col, points) in [
        (
            [52, 101, 135],
            [
                (0., 0.54),
                (0.14, 0.26),
                (0.22, 0.52),
                (0.31, 0.41),
                (0.47, 0.64),
                (0.56, 0.44),
                (0.65, 0.57),
                (0.77, 0.45),
                (0.9, 0.66),
                (1., 0.53),
            ],
        ),
        (
            [32, 73, 102],
            [
                (0., 0.4),
                (0.08, 0.56),
                (0.16, 0.49),
                (0.34, 0.73),
                (0.42, 0.51),
                (0.54, 0.67),
                (0.59, 0.61),
                (0.7, 0.7),
                (0.88, 0.32),
                (1., 0.55),
            ],
        ),
        (
            [24, 52, 75],
            [
                (0., 0.59),
                (0.05, 0.63),
                (0.13, 0.75),
                (0.22, 0.64),
                (0.31, 0.77),
                (0.48, 0.89),
                (0.61, 0.73),
                (0.73, 0.83),
                (0.94, 0.58),
                (1., 0.64),
            ],
        ),
        (
            [15, 34, 53],
            [
                (0., 0.69),
                (0.15, 0.87),
                (0.22, 0.8),
                (0.41, 0.92),
                (0.52, 0.95),
                (0.61, 0.91),
                (0.73, 0.84),
                (0.8, 0.87),
                (0.95, 0.76),
                (1., 0.68),
            ],
        ),
    ] {
        let mut mesh = egui::Mesh::default();
        for (i, (x, y)) in points.into_iter().enumerate() {
            let color = Color32::from_rgb(col[0], col[1], col[2]);
            mesh.colored_vertex(at(x, y), color);
            mesh.colored_vertex(at(x, 1.), color);
            let j = 2 * i as u32;
            if j > 0 {
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j - 1, j, j + 1);
            }
        }
        p.add(Shape::mesh(mesh));
    }
    let center = r.center();
    let active = highlight || response.hovered();
    p.circle_filled(center, 25., Color32::from_black_alpha(95));
    p.circle_stroke(
        center,
        25.,
        Stroke::new(1.7_f32, if active { Color32::from_rgb(120,240,212) } else { Color32::WHITE }),
    );
    p.add(Shape::convex_polygon(
        vec![
            center + vec2(-6., -10.),
            center + vec2(11., 0.),
            center + vec2(-6., 10.),
        ],
        if active { Color32::from_rgb(120,240,212) } else { Color32::WHITE },
        Stroke::NONE,
    ));
    if active {
        p.rect_stroke(r, 0, Stroke::new(2_f32, pal().accent), egui::StrokeKind::Inside);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
