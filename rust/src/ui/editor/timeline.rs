use super::*;
use crate::keyframes::{Interpolation, KeyframeTrackSet, TrackKind};
use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedKeyframe {
    pub target: String,
    pub kind: TrackKind,
    pub index: usize,
}

#[derive(Clone, Debug)]
struct ActiveKeyframeDrag {
    target: String,
    kind: TrackKind,
    index: usize,
    start_time_secs: f64,
    start_pointer_x: f32,
}

#[derive(Clone, Debug)]
pub struct TimelineUiState {
    pub open: bool,
    pub playing: bool,
    pub new_interpolation: Interpolation,
    pub selected: Option<SelectedKeyframe>,
    pub status: Option<(String, bool)>,
    drag: Option<ActiveKeyframeDrag>,
    #[cfg(test)]
    test_canvas_inner: Option<(f32, f32, f32)>,
    #[cfg(test)]
    test_diamonds: Vec<(TrackKind, usize, Pos2)>,
    #[cfg(test)]
    test_delete_btn: Option<Pos2>,
    #[cfg(test)]
    test_add_btns: Vec<(TrackKind, Pos2)>,
}

impl Default for TimelineUiState {
    fn default() -> Self {
        Self {
            open: true,
            playing: false,
            new_interpolation: Interpolation::Linear,
            selected: None,
            status: None,
            drag: None,
            #[cfg(test)]
            test_canvas_inner: None,
            #[cfg(test)]
            test_diamonds: Vec::new(),
            #[cfg(test)]
            test_delete_btn: None,
            #[cfg(test)]
            test_add_btns: Vec::new(),
        }
    }
}

impl TimelineUiState {
    pub fn opened(has_keyframes: bool, problem: Option<(String, bool)>) -> Self {
        Self {
            open: has_keyframes || problem.is_some(),
            status: problem,
            ..Self::default()
        }
    }
}

impl VisualEditor {
    pub fn active_keyframe_target(&self) -> &'static str {
        self.selected_widget.keyframe_target()
    }

    pub fn set_keyframe_interpolation(
        &mut self,
        values: &Values,
        target: &str,
        kind: TrackKind,
        index: usize,
        interpolation: Interpolation,
    ) -> bool {
        let before = self.snapshot(values);
        let changed = self
            .keyframes
            .set_keyframe_interpolation(target, kind, index, interpolation);
        if changed {
            self.history.record(
                "Change keyframe interpolation",
                None,
                before,
                self.snapshot(values),
            );
        }
        changed
    }

    pub fn set_track_timing(
        &mut self,
        values: &Values,
        target: &str,
        duration_secs: f64,
        looping: bool,
    ) {
        let before = self.snapshot(values);
        self.keyframes
            .set_track_timing(target, duration_secs, looping);
        self.history.record(
            "Edit timeline timing",
            Some("kf-timing"),
            before,
            self.snapshot(values),
        );
    }

    /// Exports `keyframes.json` and self-contained SceneScript files into `dir/scripts/`.
    pub fn export_scene_keyframes(&self, dir: &Path) -> Result<Vec<PathBuf>> {
        self.keyframes.export_scene_scripts(dir)
    }

    /// Exports an offline Web wallpaper (`type: "web"`) into `output_dir` with current
    /// settings and keyframe tracks. Refuses to overwrite an existing Scene folder.
    pub fn export_web_package(
        &self,
        output_dir: &Path,
        title: &str,
        values: &Values,
        local_asset: Option<PathBuf>,
    ) -> Result<crate::web_export::WebExportResult> {
        let req = crate::web_export::WebExportRequest {
            title: title.to_owned(),
            output_dir: output_dir.to_path_buf(),
            values: values.clone(),
            local_asset,
            keyframes: (!self.keyframes.is_empty()).then(|| self.keyframes.clone()),
        };
        crate::web_export::export_web_wallpaper(&req)
    }

    pub(super) fn show_keyframe_timeline(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        values: &Values,
    ) {
        let target = self.active_keyframe_target().to_owned();
        let track_snapshot = self.keyframes.tracks.get(&target).cloned().unwrap_or_default();
        let duration = track_snapshot.duration_secs.max(2.0);

        if self.timeline_ui.playing {
            let dt = f64::from(ctx.input(|i| i.stable_dt)).clamp(0.0, 0.1);
            self.keyframe_playhead_secs += dt;
            if self.keyframe_playhead_secs >= duration {
                if track_snapshot.looping {
                    self.keyframe_playhead_secs %= duration;
                } else {
                    self.keyframe_playhead_secs = duration;
                    self.timeline_ui.playing = false;
                }
            }
            ctx.request_repaint();
        }

        // Validate current selection against the live track vector lengths.
        if let Some(sel) = &self.timeline_ui.selected {
            let valid = self
                .keyframes
                .tracks
                .get(&sel.target)
                .is_some_and(|t| sel.index < track_len(t, sel.kind));
            if !valid {
                self.timeline_ui.selected = None;
            }
        }

        card(ui, |ui| {
            // Header row: title, transport, scrub, duration, loop, export buttons.
            ui.horizontal_wrapped(|ui| {
                let toggle_text = if self.timeline_ui.open {
                    "▾ Keyframe timeline"
                } else {
                    "▸ Keyframe timeline"
                };
                if ui.button(toggle_text).clicked() {
                    self.timeline_ui.open = !self.timeline_ui.open;
                }
                ui.colored_label(
                    pal().accent,
                    format!("Target: {}", self.selected_widget.label()),
                );
                ui.separator();

                let play_label = if self.timeline_ui.playing {
                    "Pause"
                } else {
                    "Play"
                };
                if ui.button(play_label).clicked() {
                    if !self.timeline_ui.playing && self.keyframe_playhead_secs >= duration {
                        self.keyframe_playhead_secs = 0.0;
                    }
                    self.timeline_ui.playing = !self.timeline_ui.playing;
                }
                if ui.button("0s").on_hover_text(tip("Jump playhead to 0.0s")).clicked() {
                    self.keyframe_playhead_secs = 0.0;
                    self.timeline_ui.playing = false;
                }
                ui.add(
                    egui::Slider::new(&mut self.keyframe_playhead_secs, 0.0..=duration)
                        .fixed_decimals(2)
                        .suffix("s")
                        .text("Scrub"),
                );

                let mut dur_edit = track_snapshot.duration_secs.max(0.5);
                let mut loop_edit = track_snapshot.looping;
                let mut timing_changed = false;
                if ui
                    .add(
                        egui::DragValue::new(&mut dur_edit)
                            .range(0.5..=120.0)
                            .speed(0.1)
                            .prefix("Len ")
                            .suffix("s"),
                    )
                    .changed()
                {
                    timing_changed = true;
                }
                if ui.checkbox(&mut loop_edit, t("Loop")).changed() {
                    timing_changed = true;
                }
                if timing_changed {
                    self.set_track_timing(values, &target, dur_edit, loop_edit);
                }

                ui.separator();
                ui.label(t("New key:"));
                for mode in Interpolation::ALL {
                    ui.selectable_value(&mut self.timeline_ui.new_interpolation, mode, t(mode.label()));
                }

                ui.separator();
                let has_keys = !self.keyframes.is_empty();
                if ui
                    .add_enabled(has_keys, egui::Button::new(t("Export SceneScript")))
                    .on_disabled_hover_text(tip("Add at least one keyframe before exporting."))
                    .clicked()
                {
                    let dest = self
                        .project_dir
                        .clone()
                        .or_else(|| FileDialog::new().pick_folder());
                    if let Some(dir) = dest {
                        match self.export_scene_keyframes(&dir) {
                            Ok(files) => {
                                self.timeline_ui.status = Some((
                                    format!(
                                        "Exported {} SceneScript file(s) + keyframes.json to {}.",
                                        files.len(),
                                        dir.display()
                                    ),
                                    false,
                                ));
                            }
                            Err(err) => {
                                self.timeline_ui.status =
                                    Some((format!("SceneScript export failed: {err}"), true));
                            }
                        }
                    }
                }
                if ui
                    .button(t("Export Web…"))
                    .on_hover_text(
                        tip("Export a separate offline Web wallpaper (type: web) with keyframes."),
                    )
                    .clicked()
                    && let Some(dir) = FileDialog::new().pick_folder()
                {
                    let title = values
                        .get("resonant_title_text")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("Wallpaper Creator Web Export");
                    match self.export_web_package(&dir, title, values, None) {
                        Ok(res) => {
                            let unsup = res.report.unsupported_scene_features.len();
                            self.timeline_ui.status = Some((
                                format!(
                                    "Exported offline Web wallpaper to {} ({} Scene-only effect(s) omitted).",
                                    res.output_dir.display(),
                                    unsup
                                ),
                                false,
                            ));
                        }
                        Err(err) => {
                            self.timeline_ui.status =
                                Some((format!("Web export failed: {err}"), true));
                        }
                    }
                }
            });

            if !self.timeline_ui.open {
                return;
            }

            // Live evaluated readout at current playhead.
            let eval = self.keyframes.evaluate(&target, self.keyframe_playhead_secs);
            ui.horizontal_wrapped(|ui| {
                let pos_str = eval
                    .position
                    .map_or_else(|| "—".into(), |(x, y)| format!("({x:.1}, {y:.1})"));
                let op_str = eval
                    .opacity
                    .map_or_else(|| "—".into(), |v| format!("{v:.2}"));
                let sc_str = eval
                    .scale
                    .map_or_else(|| "—".into(), |v| format!("{v:.2}x"));
                muted(
                    ui,
                    format!(
                        "Playhead {:.2}s · Position {} · Opacity {} · Scale {} · Total keys: {}",
                        self.keyframe_playhead_secs,
                        pos_str,
                        op_str,
                        sc_str,
                        self.keyframes.keyframe_count()
                    ),
                );
            });

            // Track lanes + interactive ruler + diamond keyframe markers.
            let gutter_w = 152.0_f32;
            let ruler_h = 22.0_f32;
            let lane_h = 28.0_f32;
            let total_h = ruler_h + lane_h * 3.0 + 6.0;
            let avail_w = ui.available_width().max(320.0);
            let track_w = (avail_w - gutter_w - 8.0).max(160.0);

            let mut add_key_request: Option<TrackKind> = None;
            #[cfg(test)]
            {
                self.timeline_ui.test_diamonds.clear();
                self.timeline_ui.test_add_btns.clear();
                self.timeline_ui.test_delete_btn = None;
            }

            ui.horizontal_top(|ui| {
                // Left gutter: track names + "+ Key" buttons.
                ui.allocate_ui_with_layout(
                    vec2(gutter_w, total_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add_space(ruler_h);
                        for kind in TrackKind::ALL {
                            ui.allocate_ui_with_layout(
                                vec2(gutter_w, lane_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_height(lane_h);
                                    ui.label(kind.label());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let btn = ui
                                                .small_button(t("+ Key"))
                                                .on_hover_text(format!(
                                                    "Add {} keyframe at {:.2}s",
                                                    kind.label(),
                                                    self.keyframe_playhead_secs
                                                ));
                                            #[cfg(test)]
                                            self.timeline_ui
                                                .test_add_btns
                                                .push((kind, btn.rect.center()));
                                            if btn.clicked() {
                                                add_key_request = Some(kind);
                                            }
                                        },
                                    );
                                },
                            );
                        }
                    },
                );

                // Right interactive timeline canvas.
                let (canvas_rect, bg_resp) =
                    ui.allocate_exact_size(vec2(track_w, total_h), Sense::click_and_drag());
                let painter = ui.painter_at(canvas_rect);
                painter.rect_filled(canvas_rect, 4.0, pal().background);
                painter.rect_stroke(
                    canvas_rect,
                    4.0_f32,
                    Stroke::new(1.0_f32, pal().edge),
                    egui::StrokeKind::Inside,
                );

                let pad_x = 12.0_f32;
                let inner_left = canvas_rect.left() + pad_x;
                let inner_right = (canvas_rect.right() - pad_x).max(inner_left + 10.0);
                let inner_w = inner_right - inner_left;
                #[cfg(test)]
                {
                    self.timeline_ui.test_canvas_inner =
                        Some((inner_left, inner_right, canvas_rect.top() + ruler_h * 0.5));
                }
                let time_to_x = |t: f64| -> f32 {
                    let frac = (t / duration).clamp(0.0, 1.0) as f32;
                    inner_left + frac * inner_w
                };
                let x_to_time = |x: f32| -> f64 {
                    let frac = ((x - inner_left) / inner_w).clamp(0.0, 1.0);
                    f64::from(frac) * duration
                };

                // Draw ruler ticks.
                let ruler_rect = Rect::from_min_max(
                    canvas_rect.min,
                    pos2(canvas_rect.right(), canvas_rect.top() + ruler_h),
                );
                painter.rect_filled(ruler_rect, 2.0, pal().surface);
                let step = if duration <= 4.0 {
                    0.5
                } else if duration <= 12.0 {
                    1.0
                } else {
                    (duration / 8.0).ceil()
                };
                let mut tick_t = 0.0;
                while tick_t <= duration + 1e-6 {
                    let x = time_to_x(tick_t);
                    painter.line_segment(
                        [pos2(x, ruler_rect.bottom() - 6.0), pos2(x, ruler_rect.bottom())],
                        Stroke::new(1.0_f32, pal().muted),
                    );
                    painter.text(
                        pos2(x, ruler_rect.top() + 3.0),
                        Align2::CENTER_TOP,
                        format!("{tick_t:.1}s"),
                        FontId::proportional(10.0),
                        pal().muted,
                    );
                    tick_t += step;
                }

                // Draw lanes, interpolation segments, and interactive diamond handles.
                let mut any_handle_interacted = false;
                let track_ref = self.keyframes.tracks.get(&target).cloned().unwrap_or_default();

                for (lane_idx, kind) in TrackKind::ALL.into_iter().enumerate() {
                    let lane_top = canvas_rect.top() + ruler_h + lane_idx as f32 * lane_h;
                    let lane_rect = Rect::from_min_max(
                        pos2(canvas_rect.left() + 1.0, lane_top),
                        pos2(canvas_rect.right() - 1.0, lane_top + lane_h),
                    );
                    if lane_idx % 2 == 1 {
                        painter.rect_filled(lane_rect, 0.0, Color32::from_white_alpha(6));
                    }
                    painter.line_segment(
                        [
                            pos2(lane_rect.left(), lane_rect.bottom()),
                            pos2(lane_rect.right(), lane_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, pal().edge),
                    );

                    let lane_y = lane_rect.center().y;
                    let lane_color = match kind {
                        TrackKind::Position => Color32::from_rgb(110, 195, 255),
                        TrackKind::Opacity => pal().accent,
                        TrackKind::Scale => Color32::from_rgb(255, 196, 108),
                    };

                    let keys = key_summaries(&track_ref, kind);
                    // Draw connecting interpolation segments between consecutive keys.
                    for pair in keys.windows(2) {
                        let x0 = time_to_x(pair[0].time_secs);
                        let x1 = time_to_x(pair[1].time_secs);
                        match pair[0].interpolation {
                            Interpolation::Hold => {
                                painter.line_segment(
                                    [pos2(x0, lane_y + 4.0), pos2(x1, lane_y + 4.0)],
                                    Stroke::new(1.5_f32, lane_color.linear_multiply(0.7)),
                                );
                                painter.line_segment(
                                    [pos2(x1, lane_y + 4.0), pos2(x1, lane_y - 4.0)],
                                    Stroke::new(1.5_f32, lane_color.linear_multiply(0.7)),
                                );
                            }
                            Interpolation::Linear => {
                                painter.line_segment(
                                    [pos2(x0, lane_y), pos2(x1, lane_y)],
                                    Stroke::new(1.5_f32, lane_color.linear_multiply(0.8)),
                                );
                            }
                            Interpolation::EaseInOut => {
                                let pts: Vec<Pos2> = (0..=8)
                                    .map(|s| {
                                        let u = s as f32 / 8.0;
                                        let eased = u * u * (3.0 - 2.0 * u);
                                        let px = x0 + (x1 - x0) * u;
                                        let py = lane_y + (0.5 - eased) * 8.0;
                                        pos2(px, py)
                                    })
                                    .collect();
                                painter.add(Shape::line(pts, Stroke::new(1.8_f32, lane_color)));
                            }
                        }
                    }

                    // Interactive diamond markers.
                    for (idx, key) in keys.iter().enumerate() {
                        let cx = time_to_x(key.time_secs);
                        let center = pos2(cx, lane_y);
                        #[cfg(test)]
                        self.timeline_ui.test_diamonds.push((kind, idx, center));
                        let hit_rect = Rect::from_center_size(center, vec2(16.0, 16.0));
                        let handle_id = Id::new(("kf-diamond", &target, kind as u8, idx));
                        let resp = ui.interact(hit_rect, handle_id, Sense::click_and_drag());

                        if resp.clicked() || resp.drag_started() {
                            any_handle_interacted = true;
                            self.timeline_ui.selected = Some(SelectedKeyframe {
                                target: target.clone(),
                                kind,
                                index: idx,
                            });
                            self.keyframe_playhead_secs = key.time_secs;
                        }
                        if resp.drag_started() {
                            let start_x = ctx
                                .input(|i| i.pointer.press_origin())
                                .map_or(cx, |p| p.x);
                            self.timeline_ui.drag = Some(ActiveKeyframeDrag {
                                target: target.clone(),
                                kind,
                                index: idx,
                                start_time_secs: key.time_secs,
                                start_pointer_x: start_x,
                            });
                            self.history
                                .begin_gesture("Drag keyframe", self.snapshot(values));
                        }
                        if resp.dragged()
                            && let Some(drag) = &mut self.timeline_ui.drag
                            && drag.target == target
                            && drag.kind == kind
                            && let Some(ptr) = resp.interact_pointer_pos()
                        {
                            any_handle_interacted = true;
                            let delta_secs =
                                f64::from((ptr.x - drag.start_pointer_x) / inner_w) * duration;
                            let raw_t = (drag.start_time_secs + delta_secs).clamp(0.0, duration);
                            let snapped_t = if ctx.input(|i| i.modifiers.alt) {
                                raw_t
                            } else {
                                (raw_t * 20.0).round() / 20.0
                            };
                            if let Some(new_idx) = self.keyframes.drag_keyframe(
                                &drag.target,
                                drag.kind,
                                drag.index,
                                snapped_t,
                                None,
                                None,
                            ) {
                                drag.index = new_idx;
                                self.timeline_ui.selected = Some(SelectedKeyframe {
                                    target: drag.target.clone(),
                                    kind: drag.kind,
                                    index: new_idx,
                                });
                                self.keyframe_playhead_secs = snapped_t;
                                self.history.update_gesture(self.snapshot(values));
                            }
                        }
                        if resp.drag_stopped() && self.timeline_ui.drag.is_some() {
                            any_handle_interacted = true;
                            self.timeline_ui.drag = None;
                            self.history.commit_gesture();
                        }

                        let is_selected = self.timeline_ui.selected.as_ref().is_some_and(|s| {
                            s.target == target && s.kind == kind && s.index == idx
                        });
                        let r = if is_selected || resp.hovered() {
                            6.5
                        } else {
                            5.0
                        };
                        let diamond = vec![
                            pos2(center.x, center.y - r),
                            pos2(center.x + r, center.y),
                            pos2(center.x, center.y + r),
                            pos2(center.x - r, center.y),
                        ];
                        painter.add(Shape::convex_polygon(
                            diamond,
                            if is_selected { Color32::WHITE } else { lane_color },
                            Stroke::new(
                                if is_selected { 2.0_f32 } else { 1.0_f32 },
                                if is_selected { pal().accent } else { pal().background },
                            ),
                        ));
                        resp.on_hover_text(format!(
                            "{} @ {:.2}s: {} ({})",
                            kind.label(),
                            key.time_secs,
                            key.value_label,
                            key.interpolation.label()
                        ));
                    }
                }

                // Scrub playhead when clicking/dragging on the ruler or empty track area.
                if !any_handle_interacted
                    && (bg_resp.clicked() || bg_resp.dragged())
                    && let Some(ptr) = bg_resp.interact_pointer_pos()
                {
                    self.keyframe_playhead_secs = x_to_time(ptr.x);
                    self.timeline_ui.playing = false;
                    ctx.request_repaint();
                }

                // Draw vertical playhead line across ruler and lanes.
                let playhead_x = time_to_x(self.keyframe_playhead_secs);
                painter.line_segment(
                    [
                        pos2(playhead_x, canvas_rect.top()),
                        pos2(playhead_x, canvas_rect.bottom()),
                    ],
                    Stroke::new(2.0_f32, pal().accent),
                );
            });

            // Handle "+ Key" requests after the lane drawing borrow ends.
            if let Some(kind) = add_key_request {
                let t = self.keyframe_playhead_secs;
                let mode = self.timeline_ui.new_interpolation;
                match kind {
                    TrackKind::Position => {
                        let (x, y) = eval.position.unwrap_or((0.0, 0.0));
                        self.set_position_keyframe(values, &target, t, x, y, mode);
                    }
                    TrackKind::Opacity => {
                        let v = eval.opacity.unwrap_or(1.0);
                        self.set_opacity_keyframe(values, &target, t, v, mode);
                    }
                    TrackKind::Scale => {
                        let v = eval.scale.unwrap_or(1.0);
                        self.set_scale_keyframe(values, &target, t, v, mode);
                    }
                }
                if let Some(track) = self.keyframes.tracks.get(&target)
                    && let Some(idx) = find_key_index(track, kind, t)
                {
                    self.timeline_ui.selected = Some(SelectedKeyframe {
                        target: target.clone(),
                        kind,
                        index: idx,
                    });
                }
            }

            // Selected keyframe inspector bar (edit time/value/interpolation + undoable delete).
            if let Some(sel) = self.timeline_ui.selected.clone()
                && let Some(track) = self.keyframes.tracks.get(&sel.target).cloned()
            {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        pal().accent,
                        format!("Selected {} #{}", sel.kind.label(), sel.index + 1),
                    );
                    match sel.kind {
                        TrackKind::Opacity => {
                            if let Some(k) = track.opacity.get(sel.index) {
                                let mut t = k.time_secs;
                                let max_t = duration.max(t);
                                let mut v = k.value;
                                let mut mode = k.interpolation;
                                let mut edited_tv = false;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut t)
                                            .range(0.0..=max_t)
                                            .speed(0.05)
                                            .prefix("t ")
                                            .suffix("s"),
                                    )
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if ui
                                    .add(egui::Slider::new(&mut v, 0.0..=1.0).text("Opacity"))
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if edited_tv
                                    && let Some(new_idx) = self.drag_keyframe(
                                        values,
                                        &sel.target,
                                        TrackKind::Opacity,
                                        sel.index,
                                        t,
                                        Some(v),
                                        None,
                                    )
                                {
                                    self.timeline_ui.selected = Some(SelectedKeyframe {
                                        target: sel.target.clone(),
                                        kind: TrackKind::Opacity,
                                        index: new_idx,
                                    });
                                    self.keyframe_playhead_secs = t;
                                }
                                for m in Interpolation::ALL {
                                    if ui.selectable_value(&mut mode, m, super::t(m.label())).changed() {
                                        self.set_keyframe_interpolation(
                                            values,
                                            &sel.target,
                                            TrackKind::Opacity,
                                            sel.index,
                                            mode,
                                        );
                                    }
                                }
                            }
                        }
                        TrackKind::Scale => {
                            if let Some(k) = track.scale.get(sel.index) {
                                let mut t = k.time_secs;
                                let max_t = duration.max(t);
                                let mut v = k.value;
                                let mut mode = k.interpolation;
                                let mut edited_tv = false;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut t)
                                            .range(0.0..=max_t)
                                            .speed(0.05)
                                            .prefix("t ")
                                            .suffix("s"),
                                    )
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut v)
                                            .range(0.05..=10.0)
                                            .speed(0.05)
                                            .prefix("Scale "),
                                    )
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if edited_tv
                                    && let Some(new_idx) = self.drag_keyframe(
                                        values,
                                        &sel.target,
                                        TrackKind::Scale,
                                        sel.index,
                                        t,
                                        Some(v),
                                        None,
                                    )
                                {
                                    self.timeline_ui.selected = Some(SelectedKeyframe {
                                        target: sel.target.clone(),
                                        kind: TrackKind::Scale,
                                        index: new_idx,
                                    });
                                    self.keyframe_playhead_secs = t;
                                }
                                for m in Interpolation::ALL {
                                    if ui.selectable_value(&mut mode, m, super::t(m.label())).changed() {
                                        self.set_keyframe_interpolation(
                                            values,
                                            &sel.target,
                                            TrackKind::Scale,
                                            sel.index,
                                            mode,
                                        );
                                    }
                                }
                            }
                        }
                        TrackKind::Position => {
                            if let Some(k) = track.position.get(sel.index) {
                                let mut t = k.time_secs;
                                let max_t = duration.max(t);
                                let mut x = k.x;
                                let mut y = k.y;
                                let mut mode = k.interpolation;
                                let mut edited_tv = false;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut t)
                                            .range(0.0..=max_t)
                                            .speed(0.05)
                                            .prefix("t ")
                                            .suffix("s"),
                                    )
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut x)
                                            .range(-1200.0..=1200.0)
                                            .speed(1.0)
                                            .prefix("X "),
                                    )
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut y)
                                            .range(-700.0..=700.0)
                                            .speed(1.0)
                                            .prefix("Y "),
                                    )
                                    .changed()
                                {
                                    edited_tv = true;
                                }
                                if edited_tv
                                    && let Some(new_idx) = self.drag_keyframe(
                                        values,
                                        &sel.target,
                                        TrackKind::Position,
                                        sel.index,
                                        t,
                                        Some(x),
                                        Some(y),
                                    )
                                {
                                    self.timeline_ui.selected = Some(SelectedKeyframe {
                                        target: sel.target.clone(),
                                        kind: TrackKind::Position,
                                        index: new_idx,
                                    });
                                    self.keyframe_playhead_secs = t;
                                }
                                for m in Interpolation::ALL {
                                    if ui.selectable_value(&mut mode, m, super::t(m.label())).changed() {
                                        self.set_keyframe_interpolation(
                                            values,
                                            &sel.target,
                                            TrackKind::Position,
                                            sel.index,
                                            mode,
                                        );
                                    }
                                }
                            }
                        }
                    }

                    let delete_pressed = !ctx.wants_keyboard_input()
                        && ctx.input(|i| {
                            i.key_pressed(egui::Key::Delete)
                                || i.key_pressed(egui::Key::Backspace)
                        });
                    let del_btn = ui.button(t("Delete keyframe"));
                    #[cfg(test)]
                    {
                        self.timeline_ui.test_delete_btn = Some(del_btn.rect.center());
                    }
                    if (del_btn.clicked() || delete_pressed)
                        && self.delete_keyframe(values, &sel.target, sel.kind, sel.index) {
                            self.timeline_ui.selected = None;
                        }
                });
            }

            if let Some((msg, is_err)) = &self.timeline_ui.status {
                if *is_err {
                    ui.colored_label(pal().danger, msg);
                } else {
                    ui.colored_label(pal().accent, msg);
                }
            }
            muted(
                ui,
                "Saving attaches keyframes to the wallpaper. They start when it loads. Export SceneScript writes them as separate files for your own scenes, and Export Web makes a standalone web wallpaper.",
            );
        });
    }
}

struct KeySummary {
    time_secs: f64,
    interpolation: Interpolation,
    value_label: String,
}

fn track_len(track: &KeyframeTrackSet, kind: TrackKind) -> usize {
    match kind {
        TrackKind::Position => track.position.len(),
        TrackKind::Opacity => track.opacity.len(),
        TrackKind::Scale => track.scale.len(),
    }
}

fn find_key_index(track: &KeyframeTrackSet, kind: TrackKind, time_secs: f64) -> Option<usize> {
    match kind {
        TrackKind::Position => track
            .position
            .iter()
            .position(|k| (k.time_secs - time_secs).abs() <= 1e-3),
        TrackKind::Opacity => track
            .opacity
            .iter()
            .position(|k| (k.time_secs - time_secs).abs() <= 1e-3),
        TrackKind::Scale => track
            .scale
            .iter()
            .position(|k| (k.time_secs - time_secs).abs() <= 1e-3),
    }
}

fn key_summaries(track: &KeyframeTrackSet, kind: TrackKind) -> Vec<KeySummary> {
    match kind {
        TrackKind::Position => track
            .position
            .iter()
            .map(|k| KeySummary {
                time_secs: k.time_secs,
                interpolation: k.interpolation,
                value_label: format!("({:.1}, {:.1})", k.x, k.y),
            })
            .collect(),
        TrackKind::Opacity => track
            .opacity
            .iter()
            .map(|k| KeySummary {
                time_secs: k.time_secs,
                interpolation: k.interpolation,
                value_label: format!("{:.2}", k.value),
            })
            .collect(),
        TrackKind::Scale => track
            .scale
            .iter()
            .map(|k| KeySummary {
                time_secs: k.time_secs,
                interpolation: k.interpolation,
                value_label: format!("{:.2}x", k.value),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run_frame(
        ctx: &egui::Context,
        editor: &mut VisualEditor,
        values: &mut Values,
        specs: &Values,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 960.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| editor.show(ui, ctx, values, specs, None));
            },
        )
    }

    fn click_at(
        ctx: &egui::Context,
        editor: &mut VisualEditor,
        values: &mut Values,
        specs: &Values,
        pos: Pos2,
    ) -> egui::FullOutput {
        let _ = run_frame(
            ctx,
            editor,
            values,
            specs,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            ctx,
            editor,
            values,
            specs,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
    }

    fn shapes_contain_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> bool {
        fn visit(shape: &Shape, needle: &str) -> bool {
            match shape {
                Shape::Text(t) => t.galley.text().contains(needle),
                Shape::Vec(list) => list.iter().any(|s| visit(s, needle)),
                _ => false,
            }
        }
        shapes.iter().any(|s| visit(&s.shape, needle))
    }

    #[test]
    fn interactive_egui_timeline_scrub_drag_delete_undo_and_halfway_opacity() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let kit = Kit::load(root)?;
        let temp = tempfile::tempdir()?;
        fs::create_dir_all(temp.path().join("materials"))?;
        let path =
            project::new_scene(temp.path(), "Timeline UI test", 1920, 1080, "preview.jpg", true)?;
        project::install(&path, &kit, true)?;
        let built = project::BuiltProject::open(path.clone(), &kit)?;
        let mut values = built.settings(&kit)?;
        let specs = built.specs(&kit)?;
        let mut editor = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);
        assert!(!editor.timeline_ui.open, "nothing to edit yet");
        editor.timeline_ui.open = true;

        let ctx = egui::Context::default();
        let initial = run_frame(&ctx, &mut editor, &mut values, &specs, vec![]);
        assert!(shapes_contain_text(
            &initial.shapes,
            "Keyframe timeline"
        ));

        // Click "+ Key" on Position and Scale via real egui pointer clicks.
        let pos_btn = editor
            .timeline_ui
            .test_add_btns
            .iter()
            .find(|(k, _)| *k == TrackKind::Position)
            .expect("Position + Key button")
            .1;
        let _ = click_at(&ctx, &mut editor, &mut values, &specs, pos_btn);
        assert_eq!(editor.keyframes.tracks["clock"].position.len(), 1);

        let scale_btn = editor
            .timeline_ui
            .test_add_btns
            .iter()
            .find(|(k, _)| *k == TrackKind::Scale)
            .expect("Scale + Key button")
            .1;
        let _ = click_at(&ctx, &mut editor, &mut values, &specs, scale_btn);
        assert_eq!(editor.keyframes.tracks["clock"].scale.len(), 1);

        // Set opacity keys: 0 at 0s, 1 at 2s (Linear), duration 4s.
        editor.set_opacity_keyframe(&values, "clock", 0.0, 0.0, Interpolation::Linear);
        editor.set_opacity_keyframe(&values, "clock", 2.0, 1.0, Interpolation::Linear);
        editor.set_scale_keyframe(&values, "clock", 2.0, 1.5, Interpolation::Hold);
        editor.set_keyframe_interpolation(&values, "clock", TrackKind::Scale, 0, Interpolation::Hold);
        editor.set_position_keyframe(&values, "clock", 2.0, 40.0, 20.0, Interpolation::EaseInOut);
        editor.set_keyframe_interpolation(
            &values,
            "clock",
            TrackKind::Position,
            0,
            Interpolation::EaseInOut,
        );

        let _ = run_frame(&ctx, &mut editor, &mut values, &specs, vec![]);

        // Scrub playhead to 1.0s (25% of 4.0s duration) via real click on the ruler.
        let (inner_left, inner_right, ruler_y) = editor
            .timeline_ui
            .test_canvas_inner
            .expect("timeline canvas inner bounds");
        let x_1s = inner_left + (inner_right - inner_left) * 0.25;
        let _ = click_at(&ctx, &mut editor, &mut values, &specs, pos2(x_1s, ruler_y));
        let scrubbed = run_frame(&ctx, &mut editor, &mut values, &specs, vec![]);
        assert!(
            (editor.keyframe_playhead_secs - 1.0).abs() < 0.05,
            "expected scrubbed playhead ~1.0s, got {}",
            editor.keyframe_playhead_secs
        );
        assert!(
            (editor.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.5).abs() < 1e-9
        );
        assert!(shapes_contain_text(&scrubbed.shapes, "Opacity 0.50"));
        assert!(shapes_contain_text(&scrubbed.shapes, "Clock (50%)"));

        // Pointer-drag the second opacity diamond from 2.0s to ~3.0s and undo as one gesture.
        let op1_pos = editor
            .timeline_ui
            .test_diamonds
            .iter()
            .find(|(k, i, _)| *k == TrackKind::Opacity && *i == 1)
            .expect("opacity key #1 diamond")
            .2;
        let x_3s = inner_left + (inner_right - inner_left) * 0.75;
        let _ = run_frame(
            &ctx,
            &mut editor,
            &mut values,
            &specs,
            vec![
                egui::Event::PointerMoved(op1_pos),
                egui::Event::PointerButton {
                    pos: op1_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &ctx,
            &mut editor,
            &mut values,
            &specs,
            vec![egui::Event::PointerMoved(pos2(x_3s, op1_pos.y))],
        );
        let _ = run_frame(
            &ctx,
            &mut editor,
            &mut values,
            &specs,
            vec![
                egui::Event::PointerMoved(pos2(x_3s, op1_pos.y)),
                egui::Event::PointerButton {
                    pos: pos2(x_3s, op1_pos.y),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let dragged_t = editor.keyframes.tracks["clock"].opacity[1].time_secs;
        assert!(
            (dragged_t - 3.0).abs() <= 0.1,
            "expected dragged keyframe near 3.0s, got {dragged_t}"
        );

        let snap = editor.history.undo().expect("undo coalesced drag");
        editor.restore(&mut values, snap);
        assert!((editor.keyframes.tracks["clock"].opacity[1].time_secs - 2.0).abs() < 1e-6);
        assert!((editor.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.5).abs() < 1e-9);

        // Select Scale keyframe #1, click "Delete keyframe" button in UI, then undo.
        let _ = run_frame(&ctx, &mut editor, &mut values, &specs, vec![]);
        let sc1_pos = editor
            .timeline_ui
            .test_diamonds
            .iter()
            .find(|(k, i, _)| *k == TrackKind::Scale && *i == 1)
            .expect("scale key #1 diamond")
            .2;
        let _ = click_at(&ctx, &mut editor, &mut values, &specs, sc1_pos);
        let del_pos = editor
            .timeline_ui
            .test_delete_btn
            .expect("Delete keyframe button");
        let _ = click_at(&ctx, &mut editor, &mut values, &specs, del_pos);
        assert_eq!(editor.keyframes.tracks["clock"].scale.len(), 1);
        let snap = editor.history.undo().expect("undo delete");
        editor.restore(&mut values, snap);
        assert_eq!(editor.keyframes.tracks["clock"].scale.len(), 2);

        // Save project & reopen -> opacity at 1.0s still matches 0.5.
        editor.save_project(&path, &kit, &values)?;
        let reopened = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);
        assert_eq!(reopened.keyframes, editor.keyframes);
        assert!((reopened.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.5).abs() < 1e-9);

        // Verify supported SceneScript + Web export from VisualEditor.
        let scene_before = project::read_editor_scene(&path)?;
        let exported_scripts = reopened.export_scene_keyframes(temp.path())?;
        assert_eq!(exported_scripts.len(), 1);
        assert!(exported_scripts[0].ends_with("creator_keyframes_clock.js"));
        let script_src = fs::read_to_string(&exported_scripts[0])?;
        assert!(script_src.contains("evaluateKeyframes"));
        assert!(script_src.contains("update"));
        assert_eq!(project::read_editor_scene(&path)?, scene_before);
        let clock = scene_before["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|layer| layer["name"] == "Resonant Kit - Local clock")
            .unwrap();
        assert!(clock["alpha"]["script"].as_str().unwrap().contains("creatorTrack"));

        // Web export refuses to overwrite Scene folder and succeeds in a separate folder.
        assert!(
            reopened
                .export_web_package(temp.path(), "Should Fail", &values, None)
                .is_err()
        );
        let web_dir = tempfile::tempdir()?;
        let web_res = reopened.export_web_package(web_dir.path(), "Timeline Web", &values, None)?;
        assert!(web_res.project_json.exists());
        assert!(web_res.app_js.exists());
        let app_js = fs::read_to_string(&web_res.app_js)?;
        assert!(app_js.contains("CREATOR_WEB_KEYFRAMES"));
        assert!(app_js.contains("evaluateTargetKeyframes"));
        Ok(())
    }
}
