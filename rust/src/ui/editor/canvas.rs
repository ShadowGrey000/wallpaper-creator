use super::*;

const GRID: f32 = 64.0;

pub(super) fn cover_crop(source: [f32; 2], target: [f32; 2]) -> Rect {
    let source_ratio = source[0] / source[1];
    let ratio = target[0] / target[1];
    Rect::from_center_size(
        pos2(0.5, 0.5),
        vec2(
            (ratio / source_ratio).min(1.0),
            (source_ratio / ratio).min(1.0),
        ),
    )
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Aspect {
    #[default]
    Project,
    Wide,
    Ultrawide,
    Superwide,
    Portrait,
    Custom,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    #[default]
    Bottom,
    Left,
    Top,
    Right,
}

#[derive(Default)]
pub(super) struct CanvasOptions {
    aspect: Aspect,
    custom: Option<[u32; 2]>,
    pub grid: bool,
    center: bool,
    edges: bool,
    adjacent: bool,
    desktop: bool,
    edge: Edge,
    thickness: Option<u32>,
    margin: Option<u32>,
}

impl CanvasOptions {
    pub fn controls(&mut self, ui: &mut Ui, native: [f32; 2]) {
        ui.horizontal_wrapped(|ui| {
            let aspects = [
                (Aspect::Project, "Project"),
                (Aspect::Wide, "16:9"),
                (Aspect::Ultrawide, "21:9"),
                (Aspect::Superwide, "32:9"),
                (Aspect::Portrait, "9:16"),
                (Aspect::Custom, "Custom"),
            ];
            egui::ComboBox::from_id_salt("canvas-aspect")
                .selected_text(
                    aspects
                        .iter()
                        .find(|(aspect, _)| *aspect == self.aspect)
                        .unwrap()
                        .1,
                )
                .show_ui(ui, |ui| {
                    for (aspect, label) in aspects {
                        ui.selectable_value(&mut self.aspect, aspect, label);
                    }
                });
            if self.aspect == Aspect::Custom {
                let [width, height] = self.custom.get_or_insert(native.map(|axis| axis as u32));
                ui.add(egui::DragValue::new(width).range(160..=16384).prefix("W "));
                ui.add(egui::DragValue::new(height).range(160..=16384).prefix("H "));
            }
            ui.checkbox(&mut self.grid, t("Grid"));
            ui.checkbox(&mut self.center, t("Centers"));
            ui.checkbox(&mut self.edges, t("Edges"));
            ui.checkbox(&mut self.adjacent, t("Widgets"));
            if self.grid || self.center || self.edges || self.adjacent {
                muted(ui, "Hold Alt to bypass snap");
            }
            ui.checkbox(&mut self.desktop, t("Desktop simulation"));
        });
        if self.desktop {
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Taskbar"));
                for (edge, label) in [
                    (Edge::Bottom, "Bottom"),
                    (Edge::Left, "Left"),
                    (Edge::Top, "Top"),
                    (Edge::Right, "Right"),
                ] {
                    ui.selectable_value(&mut self.edge, edge, label);
                }
                ui.add(
                    egui::DragValue::new(self.thickness.get_or_insert(48))
                        .range(1..=256)
                        .suffix(" px thick"),
                );
                ui.add(
                    egui::DragValue::new(self.margin.get_or_insert(24))
                        .range(0..=256)
                        .suffix(" px safe margin"),
                );
            });
        }
    }

    pub fn target(&self, native: [f32; 2]) -> [f32; 2] {
        match self.aspect {
            Aspect::Project => native,
            Aspect::Wide => [1920.0, 1080.0],
            Aspect::Ultrawide => [2520.0, 1080.0],
            Aspect::Superwide => [3840.0, 1080.0],
            Aspect::Portrait => [1080.0, 1920.0],
            Aspect::Custom => self
                .custom
                .map(|size| size.map(|axis| axis as f32))
                .unwrap_or(native),
        }
    }

    pub fn viewport(&self, native: [f32; 2], container: Rect, zoom: f32) -> CanvasViewport {
        let target = self.target(native);
        let crop = cover_crop(native, target);
        let mut viewport = CanvasViewport::new(target[0], target[1], container, zoom);
        viewport.output_size = native;
        viewport.crop = [crop.left(), crop.top(), crop.right(), crop.bottom()];
        viewport
    }

    /// All snap comparisons use preview space. The caller converts physical pixels to egui points.
    pub fn snap(
        &self,
        moving: Rect,
        viewport: &CanvasViewport,
        neighbors: &[Rect],
        tolerance: f32,
        bypass: bool,
    ) -> (egui::Vec2, [Option<f32>; 2]) {
        if bypass {
            return (egui::Vec2::ZERO, [None; 2]);
        }
        let canvas = viewport.preview_rect;
        let origin = viewport.output_to_preview(0.0, 0.0);
        let (sx, sy) = viewport.pixels_per_output();
        let solve = |axis: usize, scale: f32| {
            let coords = |rect: Rect| [rect.min[axis], rect.center()[axis], rect.max[axis]];
            let [first, center, last] = coords(canvas);
            let mut nearest = None;
            let mut compare = |point: f32, guide: f32| {
                let delta = guide - point;
                if delta.abs() <= tolerance
                    && nearest.is_none_or(|(best, _): (f32, f32)| delta.abs() < best.abs())
                {
                    nearest = Some((delta, guide));
                }
            };
            for point in coords(moving) {
                if self.edges {
                    compare(point, first);
                    compare(point, last);
                }
                if self.center {
                    compare(point, center);
                }
                if self.adjacent {
                    for &neighbor in neighbors {
                        for guide in coords(neighbor) {
                            compare(point, guide);
                        }
                    }
                }
                if self.grid {
                    let step = GRID * scale;
                    let grid_origin = origin[axis];
                    let guide = grid_origin + ((point - grid_origin) / step).round() * step;
                    if (first..=last).contains(&guide) {
                        compare(point, guide);
                    }
                }
            }
            nearest.map_or((0.0, None), |(delta, guide)| (delta, Some(guide)))
        };
        let (dx, x) = solve(0, sx);
        let (dy, y) = solve(1, sy);
        (vec2(dx, dy), [x, y])
    }

    pub fn draw_grid(&self, painter: &egui::Painter, vp: &CanvasViewport) {
        if self.grid {
            let (left, top) = vp.preview_to_output(vp.preview_rect.min);
            let (right, bottom) = vp.preview_to_output(vp.preview_rect.max);
            let (sx, sy) = vp.pixels_per_output();
            let stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(55));
            for (axis, min, max, scale) in [(0, left, right, sx), (1, top, bottom, sy)] {
                // Thin dense grids when zoomed out. Retain the same 64px alignment lattice.
                let step = GRID * (8.0 / (GRID * scale)).ceil().max(1.0);
                for i in (min / step).ceil() as i32..=(max / step).floor() as i32 {
                    let n = i as f32 * step;
                    let p = vp.output_to_preview(n, n);
                    if axis == 0 {
                        painter.vline(p.x, vp.preview_rect.y_range(), stroke);
                    } else {
                        painter.hline(vp.preview_rect.x_range(), p.y, stroke);
                    }
                }
            }
        }
    }

    pub fn desktop(&self, frame: Rect, target: [f32; 2]) -> Option<Desktop> {
        if !self.desktop {
            return None;
        }
        let scale = frame.width() / target[0];
        let axis = usize::from(matches!(self.edge, Edge::Bottom | Edge::Top));
        let thickness = (self.thickness.unwrap_or(48) as f32).min(target[axis] / 2.0) * scale;
        let mut bar = frame;
        let mut work = frame;
        match self.edge {
            Edge::Bottom => {
                bar.min.y = bar.max.y - thickness;
                work.max.y = bar.min.y;
            }
            Edge::Top => {
                bar.max.y = bar.min.y + thickness;
                work.min.y = bar.max.y;
            }
            Edge::Left => {
                bar.max.x = bar.min.x + thickness;
                work.min.x = bar.max.x;
            }
            Edge::Right => {
                bar.min.x = bar.max.x - thickness;
                work.max.x = bar.min.x;
            }
        }
        let margin =
            (self.margin.unwrap_or(24) as f32 * scale).min(work.width().min(work.height()) / 2.0);
        let safe = work.shrink(margin);
        let mut icons = Vec::new();
        for row in 0..3 {
            let pos = work.min + vec2(16.0, 16.0 + 74.0 * row as f32) * scale;
            let icon = Rect::from_min_size(pos, vec2(58.0, 58.0) * scale);
            if work.contains_rect(icon) {
                icons.push(icon);
            }
        }
        Some(Desktop { bar, safe, icons })
    }
}

pub(super) struct Desktop {
    bar: Rect,
    safe: Rect,
    icons: Vec<Rect>,
}

impl Desktop {
    pub fn collision(&self, rect: Rect) -> Option<&'static str> {
        if self.bar.intersects(rect) {
            Some("taskbar")
        } else if self.icons.iter().any(|icon| icon.intersects(rect)) {
            Some("desktop icons")
        } else if !self.safe.contains_rect(rect) {
            Some("safe margin")
        } else {
            None
        }
    }

    pub fn paint(&self, painter: &egui::Painter) {
        painter.rect_filled(
            self.bar,
            0,
            Color32::from_rgba_unmultiplied(25, 30, 43, 220),
        );
        painter.rect_stroke(
            self.safe,
            0,
            Stroke::new(1.0_f32, pal().warning.gamma_multiply(0.65)),
            egui::StrokeKind::Inside,
        );
        for (index, rect) in self.icons.iter().enumerate() {
            painter.rect_filled(*rect, 3, Color32::from_rgb(68, 96, 123));
            if rect.width() >= 20.0 {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    ["Files", "PC", "Trash"][index],
                    egui::FontId::proportional((rect.width() * 0.25).min(14.0)),
                    pal().ink,
                );
            }
        }
    }
}

pub(super) fn draw_guides(painter: &egui::Painter, frame: Rect, guides: [Option<f32>; 2]) {
    if let Some(x) = guides[0] {
        painter.vline(x, frame.y_range(), Stroke::new(1.0_f32, pal().accent));
    }
    if let Some(y) = guides[1] {
        painter.hline(frame.x_range(), y, Stroke::new(1.0_f32, pal().accent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_at_six_preview_pixels_at_two_zooms_and_alt_bypasses() {
        let options = CanvasOptions {
            center: true,
            ..Default::default()
        };
        let container = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        for zoom in [0.5, 1.0] {
            let vp = options.viewport([1920.0, 1080.0], container, zoom);
            let x = vp.preview_rect.center().x;
            let make_rect =
                |distance| Rect::from_center_size(pos2(x + distance, 120.0), vec2(40.0, 30.0));
            let (delta, lines) = options.snap(make_rect(6.0), &vp, &[], 6.0, false);
            assert_eq!(lines[0], Some(x));
            assert_eq!(delta.x, -6.0);
            assert_eq!(
                options.snap(make_rect(7.0), &vp, &[], 6.0, false).1[0],
                None
            );
            let one_pixel = vp.pixels_per_output().0;
            let (delta, lines) = options.snap(make_rect(one_pixel), &vp, &[], 6.0, true);
            assert_eq!(lines, [None; 2]);
            assert_eq!(vp.preview_delta_to_output(one_pixel + delta.x, 0.0).0, 1.0);
        }
    }

    #[test]
    fn snaps_to_grid_edges_and_neighbors_independently() {
        let vp = CanvasViewport::new(
            1920.0,
            1080.0,
            Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0)),
            1.0,
        );
        let point = Rect::from_min_size(pos2(67.0, 130.0), vec2(25.0, 32.0));
        let grid = CanvasOptions {
            grid: true,
            ..Default::default()
        };
        assert_eq!(grid.snap(point, &vp, &[], 6.0, false).1[0], Some(64.0));
        let neighbor = Rect::from_min_size(pos2(42.0, 200.0), vec2(27.0, 30.0));
        let adjacent = CanvasOptions {
            adjacent: true,
            ..Default::default()
        };
        assert_eq!(
            adjacent.snap(point, &vp, &[neighbor], 6.0, false).1[0],
            Some(69.0)
        );
        let edge = CanvasOptions {
            edges: true,
            ..Default::default()
        };
        assert_eq!(
            edge.snap(point.translate(vec2(-65.0, 0.0)), &vp, &[], 6.0, false)
                .1[0],
            Some(0.0)
        );
        assert_eq!(
            CanvasOptions::default()
                .snap(point, &vp, &[neighbor], 6.0, false)
                .1,
            [None; 2]
        );
    }

    #[test]
    fn left_taskbar_changes_collision_with_the_same_widget() {
        let mut options = CanvasOptions {
            desktop: true,
            ..Default::default()
        };
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 225.0));
        let target = [400.0, 225.0];
        let widget = Rect::from_min_size(pos2(12.0, 124.0), vec2(35.0, 22.0));
        let bottom = options.desktop(frame, target).unwrap();
        assert_ne!(bottom.collision(widget), Some("taskbar"));
        options.edge = Edge::Left;
        assert_eq!(
            options.desktop(frame, target).unwrap().collision(widget),
            Some("taskbar")
        );
        options.desktop = false;
        assert!(options.desktop(frame, target).is_none());
    }

    #[test]
    fn aspect_presets_round_trip_canvas_coordinates_and_flag_overflow() {
        let mut options = CanvasOptions {
            custom: Some([1000, 1000]),
            ..Default::default()
        };
        let native = [1920.0, 1080.0];
        let container = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut values = Values::new();
        values.insert(
            "resonant_title_text".into(),
            json!("A long heading that extends beyond the portrait canvas"),
        );
        values.insert("resonant_title_position".into(), json!("center"));
        let original = values.clone();
        let initial = options.viewport(native, container, 1.0);
        for (aspect, expected) in [
            (Aspect::Wide, 16.0 / 9.0),
            (Aspect::Ultrawide, 21.0 / 9.0),
            (Aspect::Superwide, 32.0 / 9.0),
            (Aspect::Portrait, 9.0 / 16.0),
            (Aspect::Custom, 1.0),
        ] {
            options.aspect = aspect;
            let vp = options.viewport(native, container, 0.5);
            assert!((vp.preview_rect.aspect_ratio() - expected).abs() < 0.001);
            let center = vp.preview_to_output(vp.preview_rect.center());
            assert!((center.0 - 960.0).abs() < 0.01 && (center.1 - 540.0).abs() < 0.01);
            let point = vp.preview_to_output(vp.output_to_preview(814.0, 524.0));
            assert!((point.0 - 814.0).abs() < 0.01 && (point.1 - 524.0).abs() < 0.01);
            let text = EditableWidget::Title.preview_bounds(&values, &vp);
            assert_eq!(
                vp.preview_rect.contains_rect(text),
                aspect != Aspect::Portrait && aspect != Aspect::Custom
            );
        }
        options.aspect = Aspect::Project;
        assert_eq!(
            options.viewport(native, container, 1.0).preview_rect,
            initial.preview_rect
        );
        assert_eq!(values, original);
    }
    #[test]
    fn editor_paints_preview_warnings_and_saves_no_overlay_data() -> Result<()> {
        fn contains_text(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(glyphs) => glyphs.galley.text().contains(text),
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| contains_text(shape, text)),
                _ => false,
            }
        }

        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let temp = tempfile::tempdir()?;
        std::fs::create_dir_all(temp.path().join("materials"))?;
        let path = project::new_scene(
            temp.path(),
            "Preview checks",
            1920,
            1080,
            "preview.jpg",
            true,
        )?;
        project::install(&path, &kit, true)?;
        let built = project::BuiltProject::open(path.clone(), &kit)?;
        let mut values = built.settings(&kit)?;
        values.insert("resonant_show_title".into(), json!(true));
        values.insert(
            "resonant_title_text".into(),
            json!("A long heading that extends beyond the portrait canvas"),
        );
        values.insert("resonant_title_position".into(), json!("center"));
        project::edit(&path, &kit, &values)?;
        let scene = project::read_editor_scene(&path)?;
        let metadata = std::fs::read(&path)?;
        let mut editor = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);
        editor.canvas.aspect = Aspect::Portrait;
        editor.canvas.desktop = true;
        editor.canvas.edge = Edge::Left;
        editor.canvas.grid = true;
        let specs = built.specs(&kit)?;
        let ctx = egui::Context::default();
        let painted = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| editor.show(ui, ctx, &mut values, &specs, None));
            },
        );
        assert!(
            painted
                .shapes
                .iter()
                .any(|shape| contains_text(&shape.shape, "Title may be clipped"))
        );
        assert!(!editor.history.is_dirty());
        assert_eq!(editor.save_project(&path, &kit, &values)?, 0);
        assert_eq!(project::read_editor_scene(&path)?, scene);
        assert_eq!(std::fs::read(&path)?, metadata);
        assert_eq!(built.settings(&kit)?, values);
        Ok(())
    }
}
