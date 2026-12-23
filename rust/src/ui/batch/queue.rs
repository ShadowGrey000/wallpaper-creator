use super::*;

impl Panel {
    pub(in crate::ui) fn load(path: PathBuf, presets: &Path) -> Self {
        let read = || -> Result<(Self, File, Option<Value>)> {
            fs::create_dir_all(path.parent().context("Queue path needs a parent folder.")?)?;
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            lock.try_lock()
                .context("The batch queue is already open or its lock is unavailable.")?;
            if !path.try_exists()? {
                return Ok((Self::default(), lock, None));
            }
            let document = project::read_json(&path)?;
            anyhow::ensure!(document["version"] == 1, "Unsupported batch queue version.");
            let data = document["queue"].clone();
            let panel = serde_json::from_value(data.clone())?;
            Ok((panel, lock, Some(data)))
        };

        let (mut panel, lock, saved) = match read() {
            Ok(queue) => queue,
            Err(error) => {
                return Self {
                    load_error: Some(format!(
                        "Cannot open the batch queue at {}: {error:#}",
                        path.display()
                    )),
                    ..Self::default()
                };
            }
        };
        panel.path = path;
        panel.lock = Some(lock);
        panel.saved = saved;
        panel.open = !panel.rows.is_empty();
        for row in &mut panel.rows {
            if row.complete() {
                continue;
            }
            let mut issue = row
                .item
                .validate_file()
                .err()
                .map(|error| format!("{error:#}"));
            if let Some(message) = &issue {
                let item =
                    Arc::get_mut(&mut row.item).expect("Restored rows own their intake data");
                item.source = Err(message.clone());
                row.selected = false;
            }
            if issue.is_none() {
                issue = row
                    .preset
                    .kit_for(presets)
                    .err()
                    .map(|error| format!("{error:#}"));
            }
            if let State::Waiting(plan) | State::Active(plan) = &row.state {
                let active = matches!(row.state, State::Active(_));
                panel.paused = true;
                if !plan.destination.is_dir() {
                    issue.get_or_insert("The reserved output folder is unavailable.".into());
                } else {
                    let target = plan.destination.join(&plan.name);
                    if !matches!(target.try_exists(), Ok(false)) {
                        issue.get_or_insert_with(|| {
                            format!(
                                "Review the reserved output folder before retrying: {}",
                                target.display()
                            )
                        });
                    }
                }
                if active || issue.is_some() {
                    let detail = issue.unwrap_or_else(|| "Review the job before retrying.".into());
                    row.state = State::Interrupted(if active {
                        format!("Export was interrupted. {detail}")
                    } else {
                        detail
                    });
                }
            } else if let Some(issue) = issue
                && row.item.source.is_ok()
                && matches!(row.state, State::Draft)
            {
                row.state = State::Failed(issue);
            }
        }
        panel.persist();
        panel
    }

    pub(super) fn save(&mut self) -> Result<()> {
        anyhow::ensure!(
            self.load_error.is_none(),
            "{}",
            self.load_error.as_deref().unwrap_or_default()
        );
        let data = serde_json::to_value(&*self)?;
        if self.saved.as_ref() != Some(&data) {
            project::write_json(
                &self.path,
                &serde_json::json!({"version": 1, "queue": data}),
            )?;
            self.saved = Some(data);
        }
        Ok(())
    }

    pub(in crate::ui) fn persist(&mut self) -> bool {
        self.save_error = self.save().err().map(|error| format!("{error:#}"));
        self.save_error.is_none()
    }

    pub(in crate::ui) fn running(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn move_waiting(&mut self, id: u64, up: bool) {
        let Some(index) = self.rows.iter().position(|row| row.id == id) else {
            return;
        };
        if !matches!(self.rows[index].state, State::Waiting(_)) {
            return;
        }
        let waiting = |row: &Row| matches!(row.state, State::Waiting(_));
        let other = if up {
            self.rows[..index].iter().rposition(waiting)
        } else {
            self.rows[index + 1..]
                .iter()
                .position(waiting)
                .map(|pos| pos + index + 1)
        };
        if let Some(other) = other {
            self.rows.swap(index, other);
        }
    }

    pub(in crate::ui) fn progress(&mut self, id: u64, stage: String, fraction: f32, at: Instant) {
        let Some(active) = self.active.as_mut().filter(|active| active.id == id) else {
            return;
        };
        active.fraction = active.fraction.max(fraction.clamp(0.0, 0.99));
        let row = self.rows.iter_mut().find(|row| row.id == id).unwrap();
        let State::Active(plan) = &row.state else {
            return;
        };
        // The shared pipeline maps FFmpeg's output timestamps into its encode interval.
        let encode_start = if stage == "Encoding the loop" {
            Some(0.30)
        } else if stage.starts_with("Encoding ") || stage == "Packaging the source video" {
            Some(0.06)
        } else {
            None
        };
        if let Some((start, work)) = encode_start.zip(plan.work) {
            let processed = f64::from(((fraction - start) / (0.61 - start)).clamp(0.0, 1.0)) * work;
            let (first, initial) = *active.first_sample.get_or_insert((at, processed));
            let elapsed = at.saturating_duration_since(first).as_secs_f64();
            if elapsed >= 0.5 && processed > initial {
                active.rate = Some((processed - initial) / elapsed);
            }
        }
        if active.stage != stage {
            let previous = std::mem::replace(&mut active.stage, stage);
            if !previous.is_empty() {
                row.last_stage = Some(previous);
                self.persist();
            }
        }
    }

    pub(super) fn remaining(&self) -> Option<f64> {
        let mut work = 0.0;
        for row in &self.rows {
            match &row.state {
                State::Waiting(plan) => work += plan.work?,
                State::Active(plan) => {
                    let fraction = self.active.as_ref().map_or(0.0, |active| active.fraction);
                    work += plan.work? * f64::from(1.0 - fraction);
                }
                _ => {}
            }
        }
        if work == 0.0 {
            return Some(0.0);
        }
        if self.paused {
            return None;
        }
        let rate = self
            .active
            .as_ref()
            .and_then(|active| active.rate)
            .or_else(|| {
                (self.finished_work > 0.0 && self.finished_seconds >= 0.5)
                    .then(|| self.finished_work / self.finished_seconds)
            })?;
        Some(work / rate)
    }
}

impl Creator {
    pub(in crate::ui) fn dispatch_batch(&mut self) {
        if self.job.is_some() || self.batch.paused {
            return;
        }
        let Some(ctx) = self.batch.context.clone() else {
            return;
        };
        if !self.batch.hardware_checked
            && self
                .batch
                .rows
                .iter()
                .any(|row| matches!(row.state, State::Waiting(_)))
        {
            let previous = self.hardware.clone();
            self.spawn(
                "Checking batch encoders",
                move |cancel, _, _| {
                    Ok(Event::BatchHardware(
                        media::detect(cancel).unwrap_or(previous),
                    ))
                },
                &ctx,
            );
            return;
        }
        while let Some(index) = self
            .batch
            .rows
            .iter()
            .position(|row| matches!(row.state, State::Waiting(_)))
        {
            let row = &mut self.batch.rows[index];
            let State::Waiting(plan) = &row.state else {
                unreachable!()
            };
            let export = match Panel::resolve_export(row, plan, &self.preset_dir, &self.hardware) {
                Ok(export) => export,
                Err(error) => {
                    row.state = State::Failed(format!("{error:#}"));
                    if !self.batch.persist() {
                        return;
                    }
                    continue;
                }
            };
            let id = export.id;
            row.state = State::Active(plan.clone());
            if !self.batch.persist() {
                let row = &mut self.batch.rows[index];
                let State::Active(plan) = &row.state else {
                    unreachable!()
                };
                row.state = State::Waiting(plan.clone());
                self.batch.paused = true;
                return;
            }
            self.batch.active = Some(Active {
                id,
                started: Instant::now(),
                fraction: 0.0,
                stage: String::new(),
                first_sample: None,
                rate: None,
            });
            self.spawn(
                "Starting batch export",
                move |cancel, sender, ui| {
                    let result = export
                        .run(cancel, |stage, fraction| {
                            let _ = sender.send(Event::BatchProgress(
                                id,
                                stage.into(),
                                fraction,
                                Instant::now(),
                            ));
                            ui.request_repaint();
                        })
                        .map_err(|error| format!("{error:#}"));
                    Ok(Event::BatchResult(id, result))
                },
                &ctx,
            );
            return;
        }
        self.batch.context = None;
    }

    pub(in crate::ui) fn finish_batch(
        &mut self,
        id: u64,
        result: std::result::Result<PathBuf, String>,
    ) {
        self.job = None;
        let active = self.batch.active.take().expect("Batch worker is active");
        let row = self
            .batch
            .rows
            .iter_mut()
            .find(|row| row.id == id)
            .expect("Active row exists");
        let State::Active(plan) = &row.state else {
            unreachable!()
        };
        row.state = match result {
            Ok(path) => {
                if let Some(work) = plan.work {
                    self.batch.finished_work += work;
                    self.batch.finished_seconds += active.started.elapsed().as_secs_f64();
                }
                row.selected = false;
                row.last_stage = Some("Saved project".into());
                State::Complete(path)
            }
            Err(error) if error == "Canceled." => State::Canceled(error),
            Err(error) => State::Failed(error),
        };
        self.say("Batch job finished. See the queue for results.");
        if self.batch.persist() {
            self.dispatch_batch();
        } else {
            self.batch.paused = true;
        }
    }
}
