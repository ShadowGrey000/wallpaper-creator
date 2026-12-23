use super::*;

options!(LoopMode { Off => "Off", Blend => "Seamless blend", Reverse => "Reverse", PingPong => "Ping-pong" });
options!(Curve { Linear => "Linear", EqualPower => "Equal power", Smooth => "Smooth" });
options!(ReturnAudio { Mirror => "Mirror audio", Mute => "Mute return" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoopSettings {
    pub mode: LoopMode,
    pub overlap: Option<f64>,
    pub curve: Curve,
    pub return_audio: ReturnAudio,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub start: f64,
    pub fps: f64,
    pub frames: u64,
}

impl Timing {
    pub fn new(options: &Encode, source: &Source) -> Result<Self> {
        Self::at_rate(options, source, 1.0)
    }

    fn at_rate(options: &Encode, source: &Source, rate: f64) -> Result<Self> {
        let start = options.start.unwrap_or_default();
        let video_duration = source
            .video
            .seconds()
            .or_else(|| tagged_duration(&source.video))
            .or(source.seconds);
        let end = match (options.end, video_duration) {
            (Some(end), Some(limit)) => end.min(limit),
            (end, limit) => end.or(limit).context("The clip has no known duration.")?,
        };
        let length = (end - start) / rate;
        let fps = options.fps.or(source.video.fps()).unwrap_or(30.0);
        let frames = (length * fps).round();
        ensure!(
            start.is_finite()
                && start >= 0.0
                && (1.0..=240.0).contains(&fps)
                && (1.0..=f64::from(u32::MAX)).contains(&frames),
            "Choose a valid trim range and frame rate for the loop."
        );
        Ok(Self {
            start,
            fps,
            frames: frames as u64,
        })
    }

    fn seconds(self, frames: u64) -> f64 {
        frames as f64 / self.fps
    }
}

pub(super) fn tagged_duration(stream: &Stream) -> Option<f64> {
    let mut fields = stream.tags.get("DURATION")?.split(':');
    let hours = fields.next()?.parse::<f64>().ok()?;
    let minutes = fields.next()?.parse::<f64>().ok()?;
    let seconds = fields.next()?.parse::<f64>().ok()?;
    let duration = hours * 3600.0 + minutes * 60.0 + seconds;
    (duration.is_finite() && duration > 0.0).then_some(duration)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopPlan {
    pub timing: Timing,
    settings: LoopSettings,
    overlap: u64,
    rate: f64,
}

impl LoopPlan {
    pub fn new(options: &Encode, source: &Source) -> Result<Option<Self>> {
        let settings = options.looping;
        if settings.mode == LoopMode::Off {
            return Ok(None);
        }
        ensure!(
            options.codec != Codec::Copy,
            "Choose a video encoder to construct a loop."
        );
        options.validate_framing(source)?;
        let rate = options.playback_rate();
        let timing = Timing::at_rate(options, source, rate)?;
        let overlap = if settings.mode == LoopMode::Blend {
            let seconds = settings.overlap.unwrap_or(1.0);
            let frames = (seconds * timing.fps).round();
            ensure!(
                seconds > 0.0
                    && seconds < timing.seconds(timing.frames) / 2.0
                    && frames >= 2.0
                    && 2.0 * frames < timing.frames as f64,
                "Choose a blend overlap of at least two frames and less than half the clip."
            );
            frames as u64
        } else {
            0
        };
        ensure!(
            settings.mode != LoopMode::PingPong || timing.frames >= 3,
            "Ping-pong requires at least three frames."
        );
        Ok(Some(Self {
            timing,
            settings,
            overlap,
            rate,
        }))
    }

    pub fn frames(self) -> u64 {
        match self.settings.mode {
            LoopMode::Blend => self.timing.frames - self.overlap,
            LoopMode::PingPong => 2 * self.timing.frames - 2,
            _ => self.timing.frames,
        }
    }

    pub fn duration(self) -> f64 {
        self.timing.seconds(self.frames())
    }

    // Output order is the untouched middle followed by tail-to-head interpolation.
    fn video_frame(self, index: u64) -> (u64, Option<(u64, f64)>) {
        let n = self.timing.frames;
        match self.settings.mode {
            LoopMode::Blend if index >= n - 2 * self.overlap => {
                let step = index - (n - 2 * self.overlap);
                (
                    n - self.overlap + step,
                    Some((step, step as f64 / (self.overlap - 1) as f64)),
                )
            }
            LoopMode::Blend => (index + self.overlap, None),
            LoopMode::Reverse => (n - 1 - index, None),
            LoopMode::PingPong if index >= n => (2 * n - 2 - index, None),
            _ => (index, None),
        }
    }

    pub(super) fn stage_video(
        self,
        input: &Path,
        work: &Path,
        filters: &[String],
        size: (u32, u32),
        ten_bit: bool,
        video_index: u32,
        stabilization: Option<&stabilization::Plan>,
        cancel: &AtomicBool,
    ) -> Result<FrameFile> {
        let format = if ten_bit { "yuv420p10le" } else { "yuv420p" };
        let block = size.0 as usize * size.1 as usize * 3 / if ten_bit { 1 } else { 2 };
        let path = work.join("video.raw");
        let mut cmd = self.input(input, stabilization);
        cmd.args([
            "-map",
            &format!("0:{video_index}"),
            "-an",
            "-vf",
            &filters.join(","),
            "-frames:v",
            &self.timing.frames.to_string(),
            "-c:v",
            "rawvideo",
            "-threads:v",
            "1",
            "-pix_fmt",
            format,
            "-f",
            "rawvideo",
        ])
        .arg(&path);
        run(cmd, cancel, None, |_| {})?;
        let raw = FrameFile::open(&path, block)?;
        ensure!(
            raw.len >= self.timing.frames,
            "The trimmed video ended before the planned frame count. Set an earlier trim end."
        );
        Ok(raw)
    }

    pub(super) fn sampling(self) -> String {
        format!(
            "setpts=PTS-STARTPTS,fps=fps={}:start_time=0",
            self.timing.fps
        )
    }

    fn input(self, input: &Path, stabilization: Option<&stabilization::Plan>) -> Command {
        let mut cmd = ffmpeg();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-n",
            "-ss",
            &self.timing.start.to_string(),
        ]);
        if let Some(plan) = stabilization {
            stabilization::configure(&mut cmd);
            cmd.args(["-t", &plan.length.to_string()]);
        }
        cmd.arg("-i").arg(input);
        cmd
    }

    pub(super) fn write_video(
        self,
        raw: &mut FrameFile,
        output: &Path,
        ranges: &[std::ops::Range<u64>],
        ten_bit: bool,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut out = std::io::BufWriter::new(File::create_new(output)?);
        let mut first = vec![0; raw.block];
        let mut second = vec![0; raw.block];
        let mut head = Reader::new(File::open(&raw.path)?);
        for index in ranges.iter().cloned().flatten() {
            check_cancel(cancel)?;
            let (frame, other) = self.video_frame(index);
            read_block(&mut raw.reader, frame, &mut first)?;
            if let Some((frame, weight)) = other {
                read_block(&mut head, frame, &mut second)?;
                if ten_bit {
                    for (a, b) in first.as_chunks_mut::<2>().0.iter_mut().zip(second.chunks_exact(2)) {
                        let mix = interpolate(
                            u16::from_le_bytes([a[0], a[1]]),
                            u16::from_le_bytes([b[0], b[1]]),
                            weight,
                        );
                        a.copy_from_slice(&mix.to_le_bytes());
                    }
                } else {
                    for (a, b) in first.iter_mut().zip(&second) {
                        *a = interpolate(u16::from(*a), u16::from(*b), weight) as u8;
                    }
                }
            }
            out.write_all(&first)?;
        }
        out.flush()?;
        Ok(())
    }

    pub(super) fn stage_audio(
        self,
        input: &Path,
        work: &Path,
        track: &Stream,
        rate: AudioRate,
        channels: Channels,
        cancel: &AtomicBool,
    ) -> Result<Pcm> {
        let rate = match rate {
            AudioRate::Cd => 44100,
            AudioRate::Studio => 48000,
            AudioRate::Auto => track
                .sample_rate
                .parse::<u32>()
                .ok()
                .filter(|&n| n >= 8000)
                .unwrap_or(48000),
        };
        let channels = match channels {
            Channels::Mono => 1,
            Channels::Stereo => 2,
            Channels::Auto => track.channels.clamp(1, 8),
        };
        let samples = |frames| (self.timing.seconds(frames) * f64::from(rate)).round() as u64;
        let n = samples(self.timing.frames);
        let path = work.join("audio.raw");
        let mut cmd = self.input(input, None);
        let tempo = if self.rate == 1.0 {
            String::new()
        } else {
            format!("{},", framing::tempo(self.rate))
        };
        cmd.args([
            "-map",
            &format!("0:{}", track.index),
            "-vn",
            "-af",
            &format!(
                "aresample={rate}:async=1:first_pts=0,{tempo}apad=whole_len={n},atrim=end_sample={n}"
            ),
            "-ac",
            &channels.to_string(),
            "-c:a",
            "pcm_f32le",
            "-f",
            "f32le",
        ])
        .arg(&path);
        run(cmd, cancel, None, |_| {})?;
        let pcm = Pcm {
            path: work.join("loop-audio.raw"),
            rate,
            channels,
        };
        let step = usize::try_from(channels)? * 4;
        let mut raw = FrameFile::open(&path, step)?;
        if raw.len == 0 {
            // A selected stream may lie entirely outside the trim range.
            let silence = File::options().write(true).open(&path)?;
            silence.set_len(n * step as u64)?;
            raw = FrameFile::open(&path, step)?;
        }
        ensure!(
            raw.len == n,
            "The selected audio could not be aligned to the trim."
        );
        let total = samples(self.frames());
        let mut out = std::io::BufWriter::new(File::create_new(&pcm.path)?);
        let mut remaining = total;
        match self.settings.mode {
            LoopMode::Blend => {
                let start = samples(self.overlap);
                let tail = samples(self.timing.frames - self.overlap);
                remaining -= raw.copy(start..tail, false, &mut out, cancel)?;
                // The two overlap lengths can differ by one sample after rounding.
                debug_assert_eq!(remaining, start);
                debug_assert!((n - tail).abs_diff(remaining) <= 1);
                let mut head = Reader::new(File::open(&path)?);
                let mut a = vec![0; step * 4096];
                let mut b = a.clone();
                let mut mixed = vec![0.0_f32; channels as usize];
                let mut i = 0;
                while i < remaining {
                    check_cancel(cancel)?;
                    let count = (remaining - i).min(4096);
                    let bytes = count as usize * step;
                    let available = (n - tail).saturating_sub(i).min(count);
                    let read = available as usize * step;
                    if available > 0 {
                        read_units(&mut raw.reader, tail + i, step, &mut a[..read])?;
                    }
                    if available < count {
                        read_units(&mut raw.reader, n - 1, step, &mut a[read..bytes])?;
                    }
                    read_units(&mut head, i, step, &mut b[..bytes])?;
                    for j in 0..count {
                        let t = (i + j) as f64 / (remaining - 1).max(1) as f64;
                        let (x, y) = weights(self.settings.curve, t);
                        let offset = j as usize * step;
                        for (ch, sample) in mixed.iter_mut().enumerate() {
                            let p = offset + 4 * ch;
                            *sample = read_sample(&a[p..p + 4]) * x + read_sample(&b[p..p + 4]) * y;
                        }
                        let peak = mixed
                            .iter()
                            .fold(1.0_f32, |peak, sample| peak.max(sample.abs()));
                        for sample in &mixed {
                            out.write_all(&(sample / peak).to_le_bytes())?;
                        }
                    }
                    i += count;
                }
                remaining = 0;
            }
            LoopMode::Reverse => remaining -= raw.copy(0..n, true, &mut out, cancel)?,
            LoopMode::PingPong => {
                remaining -= raw.copy(0..n, false, &mut out, cancel)?;
                if self.settings.return_audio == ReturnAudio::Mirror {
                    let end = samples(self.timing.frames - 1);
                    remaining -= raw.copy(end - remaining..end, true, &mut out, cancel)?;
                }
            }
            LoopMode::Off => unreachable!(),
        }
        let zeros = [0; 32768];
        let mut bytes = remaining * step as u64;
        while bytes > 0 {
            check_cancel(cancel)?;
            let count = bytes.min(zeros.len() as u64) as usize;
            out.write_all(&zeros[..count])?;
            bytes -= count as u64;
        }
        out.flush()?;
        Ok(pcm)
    }
}

fn interpolate(a: u16, b: u16, weight: f64) -> u16 {
    (f64::from(a) * (1.0 - weight) + f64::from(b) * weight).round() as u16
}

fn read_sample(bytes: &[u8]) -> f32 {
    let value = f32::from_le_bytes(bytes.try_into().unwrap());
    if value.is_finite() { value } else { 0.0 }
}

fn weights(curve: Curve, t: f64) -> (f32, f32) {
    let t = t as f32;
    match curve {
        Curve::Linear => (1.0 - t, t),
        Curve::Smooth => {
            let t = t * t * (3.0 - 2.0 * t);
            (1.0 - t, t)
        }
        Curve::EqualPower => {
            let angle = t * std::f32::consts::FRAC_PI_2;
            (angle.cos(), angle.sin())
        }
    }
}

use std::io::{BufReader as Reader, Seek};

pub(super) struct FrameFile {
    reader: Reader<File>,
    block: usize,
    len: u64,
    path: PathBuf,
}

impl FrameFile {
    fn open(path: &Path, block: usize) -> Result<Self> {
        let file = File::open(path)?;
        let bytes = file.metadata()?.len();
        ensure!(bytes % block as u64 == 0, "Invalid temporary media size.");
        Ok(Self {
            reader: Reader::new(file),
            block,
            len: bytes / block as u64,
            path: path.into(),
        })
    }

    fn copy(
        &mut self,
        range: std::ops::Range<u64>,
        reverse: bool,
        out: &mut impl Write,
        cancel: &AtomicBool,
    ) -> Result<u64> {
        let blocks = range.end - range.start;
        let mut left = blocks;
        let capacity = 4096;
        let mut buffer = vec![0; self.block * capacity];
        while left > 0 {
            check_cancel(cancel)?;
            let count = left.min(capacity as u64);
            let start = if reverse {
                range.start + left - count
            } else {
                range.end - left
            };
            let bytes = &mut buffer[..count as usize * self.block];
            read_units(&mut self.reader, start, self.block, bytes)?;
            if reverse {
                for sample in bytes.chunks_exact(self.block).rev() {
                    out.write_all(sample)?;
                }
            } else {
                out.write_all(bytes)?;
            }
            left -= count;
        }
        Ok(blocks)
    }
}

fn read_units(file: &mut Reader<File>, index: u64, block: usize, bytes: &mut [u8]) -> Result<()> {
    let current = file.stream_position()?;
    file.seek_relative(index as i64 * block as i64 - current as i64)?;
    file.read_exact(bytes)?;
    Ok(())
}

fn read_block(file: &mut Reader<File>, index: u64, bytes: &mut [u8]) -> Result<()> {
    read_units(file, index, bytes.len(), bytes)
}

pub(super) struct Pcm {
    path: PathBuf,
    rate: u32,
    channels: u32,
}

impl Pcm {
    pub(super) fn input(&self, cmd: &mut Command) {
        cmd.args([
            "-f",
            "f32le",
            "-ar",
            &self.rate.to_string(),
            "-ac",
            &self.channels.to_string(),
            "-i",
        ])
        .arg(&self.path);
    }

    pub(super) fn flac(&self, output: &Path, cancel: &AtomicBool) -> Result<()> {
        let mut cmd = ffmpeg();
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
        self.input(&mut cmd);
        cmd.args([
            "-af",
            "aresample=ochl=stereo:rematrix_maxval=1",
            "-c:a",
            "flac",
        ])
        .arg(output);
        run(cmd, cancel, None, |_| {})?;
        Ok(())
    }
}

pub(super) fn video_input(
    cmd: &mut Command,
    path: &Path,
    fps: f64,
    size: (u32, u32),
    ten_bit: bool,
) {
    cmd.args([
        "-f",
        "rawvideo",
        "-pixel_format",
        if ten_bit { "yuv420p10le" } else { "yuv420p" },
        "-video_size",
        &format!("{}x{}", size.0, size.1),
        "-framerate",
        &fps.to_string(),
        "-i",
    ])
    .arg(path);
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoopPreview {
    plan: LoopPlan,
    filters: Vec<String>,
    size: (u32, u32),
    video_index: u32,
    ten_bit: bool,
    stabilization: Option<stabilization::Plan>,
}

impl LoopPreview {
    pub fn new(options: &Encode, source: &Source) -> Result<Option<Self>> {
        let Some(plan) = LoopPlan::new(options, source)? else {
            return Ok(None);
        };
        options.validate_picture(source)?;
        let (w, h) = options.output_size(source);
        let divisor = (f64::from(w.max(h)) / 320.0).max(1.0);
        let reduce = |n| ((f64::from(n) / divisor).round() as u32 & !1).max(2);
        let size = (reduce(w), reduce(h));
        let mut filters = options.picture_filters(source, Some(plan.sampling()));
        filters.push(format!("scale={}:{}", size.0, size.1));
        Ok(Some(Self {
            plan,
            filters,
            size,
            video_index: source.video.index,
            ten_bit: options.ten_bit,
            stabilization: stabilization::Plan::new(options, source)?,
        }))
    }

    pub fn excerpt(&self) -> bool {
        self.plan.duration() > 12.0
    }

    pub fn render(&self, input: &Path, work: &Path, cancel: &AtomicBool) -> Result<()> {
        let n = self.plan.frames();
        let ranges = if self.excerpt() {
            let context = (4.0 * self.plan.timing.fps).floor() as u64;
            vec![n - context..n, 0..context]
        } else {
            vec![0..n]
        };
        let pass = self.stabilization.as_ref().map(|plan| plan.prepare(input, cancel)).transpose()?;
        let mut filters = self.filters.clone();
        if let Some(pass) = &pass {
            filters.insert(0, pass.filter.clone());
        }
        let mut raw = self.plan.stage_video(
            input,
            work,
            &filters,
            self.size,
            self.ten_bit,
            self.video_index,
            self.stabilization.as_ref(),
            cancel,
        )?;
        let path = work.join("preview.raw");
        self.plan
            .write_video(&mut raw, &path, &ranges, self.ten_bit, cancel)?;
        drop(raw);
        let mut cmd = ffmpeg();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-n",
            "-filter_complex_threads",
            "1",
        ]);
        video_input(
            &mut cmd,
            &path,
            self.plan.timing.fps,
            self.size,
            self.ten_bit,
        );
        cmd.args([
            "-filter_complex",
            "fps=25:eof_action=pass,split[x][y];[x]palettegen[p];[y][p]paletteuse",
            "-loop",
            "0",
        ])
        .arg(work.join("preview.gif"));
        run(cmd, cancel, None, |_| {})?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub start: f64,
    pub end: f64,
    pub weak: bool,
}

const SAMPLE_BYTES: usize = 32 * 18 * 3;

pub fn find_matches(
    input: &Path,
    source: &Source,
    timing: Timing,
    cancel: &AtomicBool,
) -> Result<Vec<Match>> {
    ensure!(
        timing.frames >= 8,
        "Select at least eight frames to find loop boundaries."
    );
    let dir = tempfile::tempdir()?;
    let window = ((timing.fps * 2.0).ceil() as u64)
        .min(timing.frames / 4)
        .max(2);
    let sample = |from: u64, count: u64, name: &str| -> Result<Vec<u8>> {
        let path = dir.path().join(name);
        let mut cmd = ffmpeg();
        cmd.args([
            "-loglevel",
            "error",
            "-nostdin",
            "-n",
            "-ss",
            &(timing.start + timing.seconds(from)).to_string(),
            "-i",
        ])
        .arg(input)
        .args([
            "-map",
            &format!("0:{}", source.video.index),
            "-an",
            "-vf",
            &format!(
                "setpts=PTS-STARTPTS,fps={}:start_time=0,scale=32:18:flags=area",
                timing.fps
            ),
            "-frames:v",
            &count.to_string(),
            "-c:v",
            "rawvideo",
            "-threads:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
        ])
        .arg(&path);
        run(cmd, cancel, None, |_| {})?;
        Ok(fs::read(path)?)
    };
    let head = sample(0, window + 2, "head.raw")?;
    let tail_from = timing.frames - window - 2;
    let tail = sample(tail_from, window + 2, "tail.raw")?;
    let head: Vec<_> = head.as_chunks::<SAMPLE_BYTES>().0.iter().collect();
    let tail: Vec<_> = tail.as_chunks::<SAMPLE_BYTES>().0.iter().collect();
    ensure!(
        head.len() >= 3 && tail.len() >= 3,
        "Too few frames were available near the trim boundaries."
    );
    let first_end = 2;
    let last_end = tail.len();
    let last_start = head.len() - 2;
    let score = |start: usize, end: usize| {
        let previous = tail[end - 2];
        let last = tail[end - 1];
        let first = head[start];
        let next = head[start + 1];
        let distance = previous
            .iter()
            .zip(last)
            .zip(first)
            .zip(next)
            .map(|(((&a, &b), &c), &d)| {
                let (a, b, c, d) = (i32::from(a), i32::from(b), i32::from(c), i32::from(d));
                let seam = c - b;
                (seam.abs() * 2 + (seam - (b - a)).abs() + ((d - c) - seam).abs()) as u32
            })
            .sum::<u32>();
        f64::from(distance) / (4.0 * SAMPLE_BYTES as f64 * 255.0)
    };
    let step = (timing.fps / 8.0).round().max(1.0) as usize;
    let mut coarse = Vec::new();
    for start in (0..=last_start).step_by(step).chain([last_start]) {
        check_cancel(cancel)?;
        for end in (first_end..=last_end).step_by(step).chain([last_end]) {
            if tail_from + end as u64 >= start as u64 + timing.frames / 2 {
                coarse.push((start, end, score(start, end)));
            }
        }
    }
    let order = |a: &(usize, usize, f64), b: &(usize, usize, f64)| {
        a.2.total_cmp(&b.2)
            .then_with(|| (b.1 as isize - b.0 as isize).cmp(&(a.1 as isize - a.0 as isize)))
    };
    coarse.sort_by(order);
    let mut basins: Vec<(usize, usize, f64)> = Vec::new();
    for (start, end, quality) in coarse {
        if basins
            .iter()
            .any(|&(s, e, _)| s.abs_diff(start) < step && e.abs_diff(end) < step)
        {
            continue;
        }
        basins.push((start, end, quality));
        if basins.len() == 3 {
            break;
        }
    }
    let mut refined = Vec::new();
    for (start, end, _) in basins {
        let mut best = (start, end, score(start, end));
        for s in start.saturating_sub(step)..=(start + step).min(last_start) {
            check_cancel(cancel)?;
            for e in end.saturating_sub(step).max(first_end)..=(end + step).min(last_end) {
                if tail_from + e as u64 >= s as u64 + timing.frames / 2 {
                    let candidate = (s, e, score(s, e));
                    if order(&candidate, &best).is_lt() {
                        best = candidate;
                    }
                }
            }
        }
        if !refined.contains(&best) {
            refined.push(best);
        }
    }
    refined.sort_by(order);
    Ok(refined
        .into_iter()
        .map(|(start, end, score)| Match {
            start: timing.start + timing.seconds(start as u64),
            end: timing.start + timing.seconds(tail_from + end as u64),
            weak: score > 0.045,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::SeekFrom, sync::Arc};

    fn fixture(args: &[&str], path: &Path) -> Result<()> {
        let mut cmd = ffmpeg();
        cmd.args(["-v", "error", "-nostdin", "-n"])
            .args(args)
            .arg(path);
        run(
            cmd,
            &AtomicBool::new(false),
            Some(Duration::from_secs(30)),
            |_| {},
        )?;
        Ok(())
    }

    fn video_count(path: &Path) -> Result<u64> {
        let mut cmd = ffmpeg_tool("WALLPAPER_CREATOR_FFPROBE", "ffprobe");
        cmd.args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(path);
        Ok(run(
            cmd,
            &AtomicBool::new(false),
            Some(Duration::from_secs(30)),
            |_| {},
        )?
        .trim()
        .parse()?)
    }

    fn kit() -> Result<Kit> {
        Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))
    }

    fn silent_texture(project: &BuiltProject, output: &Path) -> Result<Source> {
        let mut tex = File::open(
            project
                .path
                .parent()
                .unwrap()
                .join("materials/wallpaper_video.tex"),
        )?;
        tex.seek(SeekFrom::Start(91))?;
        std::io::copy(&mut tex, &mut File::create(output)?)?;
        let source = probe(output, &AtomicBool::new(false))?;
        assert!(source.audio.is_empty());
        Ok(source)
    }

    #[test]
    fn loop_blend_preview_and_lossless_audio_stay_in_sync() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("source.mp4");
        // Distinct selected and unselected tracks. A 440 Hz tone is phase-aligned at the splice.
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=96x54:r=30:d=12",
                "-f",
                "lavfi",
                "-i",
                "sine=f=110:r=48000:d=12",
                "-f",
                "lavfi",
                "-i",
                "sine=f=440:r=48000:d=12",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:a",
                "-c:v",
                "libx264",
                "-c:a",
                "alac",
            ],
            &input,
        )?;
        let original = fs::read(&input)?;
        let cancel = AtomicBool::new(false);
        let source = probe(&input, &cancel)?;
        let mut options = Encode {
            title: "Blend".into(),
            quality: Some(0),
            start: Some(1.0),
            end: Some(11.0),
            audio_index: Some(source.audio[1].index),
            looping: LoopSettings {
                mode: LoopMode::Blend,
                overlap: Some(1.0),
                curve: Curve::EqualPower,
                ..Default::default()
            },
            ..Default::default()
        };
        let saved = dir.path().join("creation-presets.json");
        let mut library = crate::creation::Library::default();
        library.change(
            &saved,
            Some("Loop".into()),
            Some(crate::creation::Creation {
                modules: None,
                kit: "control-resonant-1".into(),
                control: true,
                settings: Values::new(),
                video: options.clone(),
                folder: dir.path().to_owned(),
                apply: false,
            }),
        )?;
        let reopened = crate::creation::Library::load(&saved)?;
        let restored = &reopened.entries["Loop"].video;
        assert_eq!(restored.looping, options.looping);
        assert_eq!(restored.start, options.start);
        assert_eq!(restored.end, options.end);
        assert_eq!(restored.audio_index, options.audio_index);
        let legacy: Encode = serde_json::from_str(r#"{"audio":"auto"}"#)?;
        assert!(LoopPlan::new(&legacy, &source)?.is_none());
        let plan = LoopPlan::new(&options, &source)?.unwrap();
        assert_eq!(plan.frames(), 270);
        assert_eq!(plan.video_frame(0), (30, None));
        assert_eq!(plan.video_frame(239), (269, None));
        assert_eq!(plan.video_frame(240), (270, Some((0, 0.0))));
        assert_eq!(plan.video_frame(269), (299, Some((29, 1.0))));
        let preview = LoopPreview::new(&options, &source)?.unwrap();
        let preview_dir = tempfile::tempdir()?;
        preview.render(&input, preview_dir.path(), &cancel)?;
        let gif = preview_dir.path().join("preview.gif");
        assert_eq!(video_count(&gif)?, 225);
        let output = build(
            &input,
            dir.path(),
            &kit()?,
            true,
            &options,
            &Values::new(),
            &cancel,
            |_, _| {},
        )?;
        assert_eq!(fs::read(&input)?, original);
        let video = dir.path().join("texture.mp4");
        let texture = silent_texture(&output, &video)?;
        assert_eq!(video_count(&video)?, 270);
        assert_eq!(texture.video.seconds(), Some(9.0));
        let (reference, result) = (
            dir.path().join("reference.raw"),
            dir.path().join("result.raw"),
        );
        for (src, dst) in [(&input, &reference), (&video, &result)] {
            fixture(
                &[
                    "-i",
                    src.to_str().unwrap(),
                    "-map",
                    "0:v",
                    "-pix_fmt",
                    "yuv420p",
                    "-f",
                    "rawvideo",
                ],
                dst,
            )?;
        }
        let reference = fs::read(reference)?;
        let result = fs::read(result)?;
        let bytes = 96 * 54 * 3 / 2;
        // Exact endpoint equality on both joins verifies that only one image is present there.
        for (output_frame, input_frame) in [(0, 60), (239, 299), (240, 300), (269, 59)] {
            assert_eq!(
                &result[output_frame * bytes..(output_frame + 1) * bytes],
                &reference[input_frame * bytes..(input_frame + 1) * bytes],
                "blend endpoint at output frame {output_frame}"
            );
        }
        let audio = output.path.parent().unwrap().join(project::AUDIO_FILE);
        let mut cmd = ffmpeg();
        let pcm = dir.path().join("three.raw");
        cmd.args(["-v", "error", "-stream_loop", "2", "-i"])
            .arg(audio)
            .args(["-ac", "1", "-f", "f32le"])
            .arg(&pcm);
        run(cmd, &cancel, None, |_| {})?;
        let pcm = fs::read(pcm)?;
        assert_eq!(pcm.len(), 3 * 9 * 48000 * 4);
        let samples: Vec<_> = pcm.chunks_exact(4).map(read_sample).collect();
        for window in samples.chunks_exact(480) {
            assert!(window.iter().any(|x| x.abs() > 0.09), "silent interval");
        }
        let crossings = samples[..48000]
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count();
        assert!(
            (439..=441).contains(&crossings),
            "selected track: {crossings}"
        );
        assert!(samples.iter().all(|x| x.abs() <= 1.0));
        options.looping.overlap = Some(5.0);
        assert!(options.validate(&source).is_err());
        Ok(())
    }

    #[test]
    fn loops_reverse_real_frames_and_cancel_cleanly() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("four.mkv");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "nullsrc=s=32x32:r=4:d=1,geq=lum=40+50*N:cb=128:cr=128",
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=(1+floor(t*4))/10:s=48000:d=1",
                "-c:v",
                "ffv1",
                "-c:a",
                "pcm_f32le",
            ],
            &input,
        )?;
        let cancel = Arc::new(AtomicBool::new(false));
        let kit = kit()?;
        for (mode, return_audio, expected, audio_levels) in [
            (
                LoopMode::Reverse,
                ReturnAudio::Mirror,
                vec![190, 140, 90, 40],
                vec![4, 3, 2, 1],
            ),
            (
                LoopMode::PingPong,
                ReturnAudio::Mirror,
                vec![40, 90, 140, 190, 140, 90],
                vec![1, 2, 3, 4, 3, 2],
            ),
            (
                LoopMode::PingPong,
                ReturnAudio::Mute,
                vec![40, 90, 140, 190, 140, 90],
                vec![1, 2, 3, 4, 0, 0],
            ),
        ] {
            let folder = tempfile::tempdir_in(dir.path())?;
            let options = Encode {
                title: "Direction".into(),
                quality: Some(0),
                looping: LoopSettings {
                    mode,
                    return_audio,
                    ..Default::default()
                },
                ..Default::default()
            };
            let output = build(
                &input,
                folder.path(),
                &kit,
                true,
                &options,
                &Values::new(),
                &cancel,
                |_, _| {},
            )?;
            let video = folder.path().join("texture.mp4");
            let texture = silent_texture(&output, &video)?;
            assert_eq!(texture.video.seconds(), Some(expected.len() as f64 / 4.0));
            let raw = folder.path().join("verify.raw");
            fixture(
                &[
                    "-i",
                    video.to_str().unwrap(),
                    "-map",
                    "0:v",
                    "-pix_fmt",
                    "yuv420p",
                    "-f",
                    "rawvideo",
                ],
                &raw,
            )?;
            let raw = fs::read(raw)?;
            assert_eq!(
                raw.chunks_exact(1536).map(|p| p[0]).collect::<Vec<_>>(),
                expected
            );
            let audio = output.path.parent().unwrap().join(project::AUDIO_FILE);
            let raw = folder.path().join("verify-audio.raw");
            fixture(&["-i", audio.to_str().unwrap(), "-f", "f32le"], &raw)?;
            let raw = fs::read(raw)?;
            let blocks = raw.chunks_exact(12000 * 8);
            assert_eq!(blocks.len(), audio_levels.len());
            for (chunk, level) in blocks.zip(audio_levels) {
                let sample = read_sample(&chunk[4096..4100]);
                assert!(
                    (sample - level as f32 * 0.1 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.005,
                    "{sample} at level {level}"
                );
            }
        }
        let folder = tempfile::tempdir_in(dir.path())?;
        let options = Encode {
            looping: LoopSettings {
                mode: LoopMode::Reverse,
                ..Default::default()
            },
            ..Default::default()
        };
        let error = build(
            &input,
            folder.path(),
            &kit,
            true,
            &options,
            &Values::new(),
            &cancel,
            |message, _| {
                if message == "Constructing the loop" {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        )
        .err()
        .context("Expected cancellation")?;
        assert!(error.to_string().contains("Canceled"));
        assert_eq!(fs::read_dir(folder.path())?.count(), 0);
        assert!(input.is_file());
        Ok(())
    }

    #[test]
    fn loop_fractional_rate_and_absent_audio() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("ntsc.mp4");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=64x36:r=30000/1001",
                "-frames:v",
                "28",
                "-c:v",
                "libx264",
            ],
            &input,
        )?;
        let cancel = AtomicBool::new(false);
        let source = probe(&input, &cancel)?;
        let options = Encode {
            title: "Silent direction".into(),
            looping: LoopSettings {
                mode: LoopMode::PingPong,
                ..Default::default()
            },
            ..Default::default()
        };
        let plan = LoopPlan::new(&options, &source)?.unwrap();
        let kit = kit()?;
        let output = build(
            &input,
            dir.path(),
            &kit,
            true,
            &options,
            &Values::new(),
            &cancel,
            |_, _| {},
        )?;
        let video = dir.path().join("ntsc-texture.mp4");
        let texture = silent_texture(&output, &video)?;
        assert_eq!(video_count(&video)?, 54);
        assert!((texture.video.seconds().unwrap() - plan.duration()).abs() < 0.0001);
        assert!(
            !output
                .path
                .parent()
                .unwrap()
                .join(project::AUDIO_FILE)
                .exists()
        );
        Ok(())
    }

    #[test]
    fn loop_detection_ranks_periodic_motion_and_flags_a_cut() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cancel = AtomicBool::new(false);
        let repeated = dir.path().join("repeat.mkv");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "nullsrc=s=64x36:r=24:d=4,geq=lum='128+90*sin(2*PI*(X/32-N/48))':cb=128:cr=128",
                "-c:v",
                "ffv1",
            ],
            &repeated,
        )?;
        let options = Encode {
            start: Some(0.0),
            end: Some(4.0),
            ..Default::default()
        };
        let source = probe(&repeated, &cancel)?;
        let matches = find_matches(&repeated, &source, Timing::new(&options, &source)?, &cancel)?;
        let best = matches.first().unwrap();
        let period = (best.end - best.start) / 2.0;
        assert!(
            (period - period.round()).abs() <= 1.0 / 48.0 + 1e-8,
            "{matches:?}"
        );
        assert!(!best.weak);
        assert_eq!(options.end, Some(4.0));

        let cut = dir.path().join("cut.mkv");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "nullsrc=s=64x36:r=24:d=4,geq=lum='if(lt(N,48),24,225)':cb=128:cr=128",
                "-c:v",
                "ffv1",
            ],
            &cut,
        )?;
        let source = probe(&cut, &cancel)?;
        let matches = find_matches(&cut, &source, Timing::new(&options, &source)?, &cancel)?;
        assert!(
            !matches.is_empty() && matches.iter().all(|m| m.weak),
            "{matches:?}"
        );
        Ok(())
    }
}
