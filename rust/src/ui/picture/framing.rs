use super::*;
use egui::{Rect, pos2};
use media::Fit;
use media::framing::{Crop, detect_bars};

#[derive(Default)]
pub(in crate::ui) struct FramingControls {
    preview: Option<Preview>,
    study: Option<BarStudy>,
    time: f64,
    subject: bool,
    crop_ratio: Option<(u32, u32)>,
    target_ratio: Option<(u32, u32)>,
    drag: Option<(Crop, Option<(bool, bool)>)>,
}

struct BarStudy {
    trim: (f64, f64),
    cancel: Arc<AtomicBool>,
    updates: Receiver<Result<Option<Crop>>>,
    result: Option<Result<Option<Crop>>>,
}

impl Drop for BarStudy {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(in crate::ui) fn framing(
    ui: &mut Ui,
    options: &mut Encode,
    source: &Source,
    path: &Path,
    controls: &mut FramingControls,
) {
    egui::CollapsingHeader::new(t("Crop and framing")).show(ui, |ui| {
        let bounds = source.video.display_size();
        let full = Crop::full(bounds);
        let source_length = options.source_clip_length(source).unwrap_or_default();
        let start = options.start.unwrap_or_default();
        let trim = (start, start + source_length);
        if controls.study.as_ref().is_some_and(|study| study.trim != trim) {
            controls.study = None;
        }
        let limit = (source_length - source.video.fps().map_or(0.25, |fps| 1.0 / fps)).max(0.0);
        controls.time = controls.time.clamp(0.0, limit);
        ui.add(egui::Slider::new(&mut controls.time, 0.0..=limit).text("Source frame (s)"));
        let before_ratio = controls.crop_ratio;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut controls.subject, false, t("Crop"));
            ui.selectable_value(&mut controls.subject, true, t("Subject"));
            let (selected, automatic) = if controls.subject {
                (&mut controls.target_ratio, "Output ratio")
            } else {
                (&mut controls.crop_ratio, "Free ratio")
            };
            let label = |ratio: Option<(u32, u32)>| ratio.map_or_else(|| automatic.to_string(), |(w,h)| format!("{w}:{h}"));
            ComboBox::from_id_salt("framing ratio")
                .selected_text(label(*selected))
                .show_ui(ui, |ui| {
                    for ratio in [None, Some((16, 9)), Some((9, 16)), Some((1, 1)), Some((4, 3))] {
                        ui.selectable_value(selected, ratio, label(ratio));
                    }
                });
        });
        let saved = if controls.subject { options.framing_subject } else { options.crop };
        let original = saved.unwrap_or(full).clamped(bounds);
        let mut crop = original;
        let ratio = if controls.subject { None } else { controls.crop_ratio };
        if before_ratio != ratio && let Some(ratio) = ratio {
            crop = crop.locked(ratio, bounds);
        }
        match options.framing_preview(source, controls.time) {
            Ok(plan) => {
                if controls.preview.as_ref().is_none_or(|p| !p.matches(&plan)) {
                    controls.preview = Some(Preview::new(Some(plan)));
                    controls.drag = None;
                }
                if let Some(texture) = controls.preview.as_mut().unwrap().still_texture(ui, path) {
                    crop = canvas(ui, &texture, controls, bounds, crop, ratio);
                }
            }
            Err(error) => {
                muted(ui, error.to_string());
            }
        }
        let mut edited = false;
        ui.horizontal_wrapped(|ui| {
            for (label, edge, max) in [
                ("Left", &mut crop.left, bounds.0),
                ("Top", &mut crop.top, bounds.1),
                ("Right", &mut crop.right, bounds.0),
                ("Bottom", &mut crop.bottom, bounds.1),
            ] {
                edited |= ui.add(egui::DragValue::new(edge).range(0..=max)
                    .speed(2.0).prefix(format!("{label} "))).changed();
            }
        });
        if edited {
            crop = crop.clamped(bounds);
            if let Some(ratio) = ratio {
                crop = crop.locked(ratio, bounds);
            }
        }
        if crop != original {
            if controls.subject {
                options.framing_subject = Some(crop);
            } else {
                set_crop(options, crop, full);
            }
        }
        if ui.small_button(t(if controls.subject { "Clear subject" } else { "Reset crop" })).clicked() {
            if controls.subject {
                options.framing_subject = None;
            } else {
                options.crop = None;
            }
        }
        muted(ui, "Drag a corner to resize or the center to move. Click the image and use arrow keys to nudge by 2 px.");
        bar_tools(ui, options, source, path, controls, trim, full);
        smart_tools(ui, options, controls.target_ratio, bounds);
    });
}

fn set_crop(options: &mut Encode, crop: Crop, full: Crop) {
    options.crop = (crop != full).then_some(crop);
    if options.crop.is_some() && options.fit == Fit::Crop {
        options.fit = Fit::Pad;
    }
}

fn canvas(
    ui: &mut Ui,
    texture: &egui::TextureHandle,
    controls: &mut FramingControls,
    bounds: (u32, u32),
    mut crop: Crop,
    ratio: Option<(u32, u32)>,
) -> Crop {
    let source_size = vec2(bounds.0 as f32, bounds.1 as f32);
    let scale = (ui.available_width() / source_size.x)
        .min(260.0 / source_size.y)
        .max(0.001);
    let (image, response) =
        ui.allocate_exact_size(source_size * scale, egui::Sense::click_and_drag());
    let painter = ui.painter_at(image);
    painter.image(
        texture.id(),
        image,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        Color32::WHITE,
    );
    let screen = |c: Crop| {
        Rect::from_min_max(
            image.min + vec2(c.left as f32, c.top as f32) * scale,
            image.min + vec2(c.right as f32, c.bottom as f32) * scale,
        )
    };
    let corner = |r: Rect, right, bottom| {
        pos2(
            if right { r.right() } else { r.left() },
            if bottom { r.bottom() } else { r.top() },
        )
    };
    let corners = [(false, false), (true, false), (false, true), (true, true)];
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    if response.drag_started()
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
    {
        let rect = screen(crop);
        let handle = corners
            .into_iter()
            .min_by(|&(ar, ab), &(br, bb)| {
                corner(rect, ar, ab)
                    .distance(origin)
                    .total_cmp(&corner(rect, br, bb).distance(origin))
            })
            .filter(|&(r, b)| corner(rect, r, b).distance(origin) <= 12.0);
        controls.drag = (handle.is_some() || rect.contains(origin)).then_some((crop, handle));
    }
    if response.dragged()
        && let Some((base, handle)) = controls.drag
        && let Some((origin, pointer)) =
            ui.input(|input| Some((input.pointer.press_origin()?, input.pointer.interact_pos()?)))
    {
        let delta = (pointer - origin) / scale;
        let (dx, dy) = (
            (delta.x / 2.0).round() as i32 * 2,
            (delta.y / 2.0).round() as i32 * 2,
        );
        crop = if let Some((right, bottom)) = handle {
            resize(base, dx, dy, right, bottom, bounds, ratio)
        } else {
            base.moved(dx, dy, bounds)
        };
    }
    if response.drag_stopped() {
        controls.drag = None;
    }
    if response.has_focus() {
        let (dx, dy) = ui.input_mut(|input| {
            let mut step = |key| i32::from(input.consume_key(egui::Modifiers::NONE, key)) * 2;
            (
                step(egui::Key::ArrowRight) - step(egui::Key::ArrowLeft),
                step(egui::Key::ArrowDown) - step(egui::Key::ArrowUp),
            )
        });
        crop = crop.moved(dx, dy, bounds);
    }
    let rect = screen(crop);
    let dim = Color32::from_black_alpha(140);
    for area in [
        Rect::from_min_max(image.min, pos2(image.right(), rect.top())),
        Rect::from_min_max(pos2(image.left(), rect.bottom()), image.max),
        Rect::from_min_max(pos2(image.left(), rect.top()), rect.left_bottom()),
        Rect::from_min_max(rect.right_top(), pos2(image.right(), rect.bottom())),
    ] {
        painter.rect_filled(area, 0.0, dim);
    }
    let color = ui.visuals().selection.stroke.color;
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.5_f32, color),
        egui::StrokeKind::Inside,
    );
    for (r, b) in corners {
        painter.circle_filled(corner(rect, r, b), 4.0, color);
    }
    crop
}

fn resize(
    base: Crop,
    dx: i32,
    dy: i32,
    right: bool,
    bottom: bool,
    bounds: (u32, u32),
    ratio: Option<(u32, u32)>,
) -> Crop {
    let (ax, ay) = (
        if right { base.left } else { base.right },
        if bottom { base.top } else { base.bottom },
    );
    let (w, h) = base.size();
    let max = (
        if right { bounds.0 - ax } else { ax },
        if bottom { bounds.1 - ay } else { ay },
    );
    let w = w
        .saturating_add_signed(if right { dx } else { -dx })
        .clamp(2, max.0);
    let h = h
        .saturating_add_signed(if bottom { dy } else { -dy })
        .clamp(2, max.1);
    let rect = Crop::full((w, h));
    let (w, h) = ratio.map_or(rect, |ratio| rect.locked(ratio, max)).size();
    let left = if right { ax } else { ax - w };
    let top = if bottom { ay } else { ay - h };
    Crop {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

fn bar_tools(
    ui: &mut Ui,
    options: &mut Encode,
    source: &Source,
    path: &Path,
    controls: &mut FramingControls,
    trim: (f64, f64),
    full: Crop,
) {
    if controls.study.as_ref().is_some_and(|s| s.result.is_none()) {
        ui.horizontal(|ui| {
            ui.spinner();
            if ui.button(t("Cancel bar scan")).clicked() {
                controls.study = None;
            }
        });
    } else if ui
        .add_enabled(trim.1 > trim.0, egui::Button::new(t("Detect black bars")))
        .clicked()
    {
        let (tx, updates) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (path, source, ctx) = (path.to_owned(), source.clone(), ui.ctx().clone());
        std::thread::spawn(move || {
            let _ = tx.send(detect_bars(&path, &source, trim.0, trim.1, &flag));
            ctx.request_repaint();
        });
        controls.study = Some(BarStudy {
            trim,
            cancel,
            updates,
            result: None,
        });
    }
    if let Some(study) = &mut controls.study {
        if study.result.is_none() {
            match study.updates.try_recv() {
                Ok(result) => study.result = Some(result),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    study.result = Some(Err(anyhow::anyhow!("Bar scan stopped.")));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => (),
            }
        }
        match &study.result {
            Some(Ok(Some(crop))) => {
                ui.label(format!(
                    "Suggested edges  L {}  T {}  R {}  B {}",
                    crop.left, crop.top, crop.right, crop.bottom
                ));
                if ui.button(t("Apply suggested crop")).clicked() {
                    set_crop(options, *crop, full);
                    controls.subject = false;
                }
            }
            Some(Ok(None)) => muted(ui, "No consistent black bars found."),
            Some(Err(error)) => muted(ui, error.to_string()),
            None => (),
        }
    }
}

fn smart_tools(ui: &mut Ui, options: &mut Encode, ratio: Option<(u32, u32)>, bounds: (u32, u32)) {
    let Some(subject) = options.framing_subject else {
        return;
    };
    let (w, h) = ratio
        .map(|(w, h)| {
            let scale = 1080 / (2 * w.min(h));
            (2 * w * scale, 2 * h * scale)
        })
        .or(options.width.zip(options.height))
        .unwrap_or(bounds);
    if w < 16 || h < 16 || w > 8192 || h > 8192 || w % 2 != 0 || h % 2 != 0 {
        muted(ui, "Choose valid even output dimensions for smart framing.");
        return;
    }
    let (mut a, mut b) = (w, h);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let crop = subject.clamped(bounds).frame((w / a, h / a), bounds);
    if crop.is_none() {
        muted(
            ui,
            "The subject is too large for this aspect ratio. Padding keeps it visible.",
        );
    }
    let label = if crop.is_some() {
        "Apply smart crop"
    } else {
        "Apply padding"
    };
    if ui.button(format!("{label} · {w} × {h}")).clicked() {
        options.crop = crop.filter(|&c| c != Crop::full(bounds));
        options.width = Some(w);
        options.height = Some(h);
        options.upscale = None;
        options.fit = Fit::Pad;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_translates_pointer_and_keyboard_into_even_source_edges() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "fixture",
            egui::ColorImage::new([2, 2], Color32::BLUE),
            Default::default(),
        );
        let mut controls = FramingControls::default();
        let bounds = (200, 100);
        let mut crop = Crop {
            left: 40,
            top: 20,
            right: 120,
            bottom: 60,
        };
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(416., 310.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crop = canvas(ui, &texture, &mut controls, bounds, crop, Some((2, 1)));
                    });
                },
            )
        };
        let output = draw(vec![]);
        let image = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture.id() => {
                    Some(mesh.calc_bounds())
                }
                _ => None,
            })
            .unwrap();
        let point =
            |x: f32, y: f32| image.min + vec2(x * image.width() / 200., y * image.height() / 100.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let corner = point(120., 60.);
        draw(vec![
            egui::Event::PointerMoved(corner),
            button(corner, true),
        ]);
        let resized = point(144., 72.);
        draw(vec![egui::Event::PointerMoved(resized)]);
        draw(vec![button(resized, false)]);
        let inside = point(88., 46.);
        draw(vec![
            egui::Event::PointerMoved(inside),
            button(inside, true),
        ]);
        let moved = point(98., 52.);
        draw(vec![egui::Event::PointerMoved(moved)]);
        draw(vec![button(moved, false)]);
        draw(vec![egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(
            crop,
            Crop {
                left: 52,
                top: 26,
                right: 156,
                bottom: 78
            }
        );
    }
}
