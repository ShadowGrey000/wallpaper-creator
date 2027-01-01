//! Optional local AI tools: upscaling and picture depth. Nothing is bundled.
//! Each tool is downloaded once when the person asks for it, checked against a
//! known SHA-256, and then runs on this PC only.
use crate::{media, net::Pinned, support};
use anyhow::{Context, Result, ensure};
use image::{GrayImage, Luma, RgbImage, imageops::FilterType};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{OnceLock, atomic::{AtomicBool, Ordering}},
};

const LONGEST_SIDE: u32 = 3840;
/// Frames upscaled at a time, so a long video doesn't fill the disk.
const CHUNK: u64 = 120;

#[derive(Clone, Copy, PartialEq)]
pub enum Tool {
    Upscaler,
    Depth,
}

struct Part {
    source: Pinned,
    /// Files to unpack from a zip, as (path in the zip, path in the tool folder).
    unpack: &'static [(&'static str, &'static str)],
    file: &'static str,
}

const UPSCALER: [Part; 1] = [Part {
    source: Pinned {
        url: "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesrgan-ncnn-vulkan-20220424-windows.zip",
        bytes: 45_474_481,
        sha256: "abc02804e17982a3be33675e4d471e91ea374e65b70167abc09e31acb412802d",
    },
    unpack: &[
        ("realesrgan-ncnn-vulkan.exe", "realesrgan-ncnn-vulkan.exe"),
        ("vcomp140.dll", "vcomp140.dll"),
        ("README_windows.md", "README.md"),
        ("models/realesr-animevideov3-x2.bin", "models/realesr-animevideov3-x2.bin"),
        ("models/realesr-animevideov3-x2.param", "models/realesr-animevideov3-x2.param"),
        ("models/realesrgan-x4plus.bin", "models/realesrgan-x4plus.bin"),
        ("models/realesrgan-x4plus.param", "models/realesrgan-x4plus.param"),
    ],
    file: "upscaler.zip",
}];

const DEPTH: [Part; 2] = [
    Part {
        source: Pinned {
            url: "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-win-x64-1.32.0.zip",
            bytes: 96_945_131,
            sha256: "aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127",
        },
        unpack: &[
            ("onnxruntime-win-x64-1.32.0/lib/onnxruntime.dll", "onnxruntime.dll"),
            ("onnxruntime-win-x64-1.32.0/LICENSE", "ONNX Runtime LICENSE.txt"),
            (
                "onnxruntime-win-x64-1.32.0/ThirdPartyNotices.txt",
                "ONNX Runtime ThirdPartyNotices.txt",
            ),
        ],
        file: "onnxruntime.zip",
    },
    Part {
        source: Pinned {
            url: "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/4472b7362082ad9968fee890ca0f1e5aca36b93d/onnx/model_fp16.onnx",
            bytes: 49_642_442,
            sha256: "2df6223f206b5164e21f664ace61dabeb9bb6a49b8b5a3e00510b4807d0f5b04",
        },
        unpack: &[],
        file: "depth-anything-v2-small.onnx",
    },
];

impl Tool {
    fn parts(self) -> &'static [Part] {
        match self {
            Self::Upscaler => &UPSCALER,
            Self::Depth => &DEPTH,
        }
    }

    fn folder(self) -> Result<PathBuf> {
        Ok(support::data_folder()
            .context("Windows has no local app folder.")?
            .join("models")
            .join(match self {
                Self::Upscaler => "upscaler",
                Self::Depth => "depth",
            }))
    }

    pub fn megabytes(self) -> u64 {
        self.parts().iter().map(|part| part.source.bytes).sum::<u64>().div_ceil(1_000_000)
    }

    pub fn credit(self) -> &'static str {
        match self {
            Self::Upscaler => "Real-ESRGAN (BSD 3-Clause) from its GitHub release",
            Self::Depth => {
                "ONNX Runtime (MIT) from GitHub and Depth Anything V2 Small (Apache 2.0) from Hugging Face"
            }
        }
    }

    pub fn installed(self) -> bool {
        self.folder().is_ok_and(|folder| {
            self.parts().iter().all(|part| {
                if part.unpack.is_empty() {
                    folder.join(part.file).is_file()
                } else {
                    part.unpack.iter().all(|(_, name)| folder.join(name).is_file())
                }
            })
        })
    }

    pub fn remove(self) -> Result<()> {
        let folder = self.folder()?;
        if folder.is_dir() {
            fs::remove_dir_all(folder).context("The tool is in use. Restart Wallpaper Creator and try again.")?;
        }
        Ok(())
    }

    pub fn install_if_missing(
        self,
        cancel: &AtomicBool,
        report: impl FnMut(&str, f32) + Send,
    ) -> Result<()> {
        if self.installed() { Ok(()) } else { self.install(cancel, report) }
    }

    pub fn install(self, cancel: &AtomicBool, mut report: impl FnMut(&str, f32) + Send) -> Result<()> {
        let folder = self.folder()?;
        fs::create_dir_all(&folder)?;
        let total = self.parts().iter().map(|part| part.source.bytes).sum::<u64>() as f32;
        let mut before = 0.0;
        for part in self.parts() {
            let file = folder.join(part.file);
            let share = part.source.bytes as f32 / total;
            part.source.fetch(&file, cancel, |fraction| {
                report("Downloading the AI tool", before + fraction.min(1.0) * share);
            })?;
            before += share;
            if part.unpack.is_empty() {
                continue;
            }
            let mut archive = zip::ZipArchive::new(fs::File::open(&file)?)?;
            for (inside, name) in part.unpack {
                let target = folder.join(name);
                fs::create_dir_all(target.parent().context("Invalid tool folder")?)?;
                let mut output = tempfile::NamedTempFile::new_in(&folder)?;
                std::io::copy(&mut archive.by_name(inside)?, &mut output)?;
                output.flush()?;
                output.persist(target)?;
            }
            drop(archive);
            fs::remove_file(&file)?;
        }
        ensure!(self.installed(), "The AI tool is incomplete. Try the download again.");
        Ok(())
    }
}

/// Real-ESRGAN models for different sources.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Detail {
    #[default]
    Fast,
    Photo,
}

impl media::Choice for Detail {
    const ITEMS: &'static [Self] = &[Self::Fast, Self::Photo];

    fn label(self) -> &'static str {
        match self {
            Self::Fast => "Fast (videos and art)",
            Self::Photo => "Detailed (photos, much slower)",
        }
    }
}

impl Detail {
    fn model(self) -> (&'static str, &'static str) {
        match self {
            Self::Fast => ("realesr-animevideov3", "2"),
            Self::Photo => ("realesrgan-x4plus", "4"),
        }
    }
}

fn esrgan(input: &Path, output: &Path, detail: Detail, cancel: &AtomicBool) -> Result<()> {
    let folder = Tool::Upscaler.folder()?;
    let (model, scale) = detail.model();
    let mut command = media::command(folder.join("realesrgan-ncnn-vulkan.exe"));
    command.arg("-i").arg(input).arg("-o").arg(output);
    command.args(["-n", model, "-s", scale, "-f", "png", "-m"]).arg(folder.join("models"));
    media::run(command, cancel, None, |_| {})
        .context("The AI upscaler stopped. It needs a graphics card with Vulkan support.")?;
    Ok(())
}

/// Doubles the size, but keeps the longest side within what a wallpaper can use.
pub fn upscaled_size(width: u32, height: u32) -> Option<(u32, u32)> {
    let long = width.max(height).max(1);
    if long >= LONGEST_SIDE {
        return None;
    }
    let scale = (f64::from(LONGEST_SIDE) / f64::from(long)).min(2.0);
    let side = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32 * 2).max(2);
    Some((side(width), side(height)))
}

/// Upscales a picture to a PNG file.
pub fn upscale_picture(
    picture: &Path,
    output: &Path,
    detail: Detail,
    cancel: &AtomicBool,
) -> Result<()> {
    let work = tempfile::tempdir()?;
    // FFmpeg reads more formats and applies the camera's rotation.
    let plain = work.path().join("in.png");
    let mut convert = media::ffmpeg();
    convert.args(["-v", "error", "-nostdin", "-i"]).arg(picture);
    convert.args(["-frames:v", "1", "-pix_fmt", "rgb24"]).arg(&plain);
    media::run(convert, cancel, None, |_| {}).context("The picture could not be read")?;
    let (width, height) = image::image_dimensions(&plain)?;
    let (width, height) = upscaled_size(width, height)
        .context("This picture is already 4K or larger, so there is nothing to gain.")?;
    let large = work.path().join("out.png");
    esrgan(&plain, &large, detail, cancel)?;
    image::open(&large)?
        .resize_exact(width, height, FilterType::Lanczos3)
        .save(output)?;
    Ok(())
}

/// Upscales a whole video without sound loss and returns the new file.
pub fn upscale_video(
    video: &Path,
    source: &media::Source,
    detail: Detail,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<PathBuf> {
    let (shown_width, shown_height) = source.video.display_size();
    let (width, height) = upscaled_size(shown_width, shown_height)
        .context("This video is already 4K or larger, so there is nothing to gain.")?;
    let fps = source.video.fps().context("The video has no frame rate.")?;
    let seconds = source.seconds.context("The video has no known length.")?;
    let frames = ((seconds * fps).round() as u64).max(1);
    let cache = support::data_folder()
        .context("Windows has no local app folder.")?
        .join("upscaled");
    fs::create_dir_all(&cache)?;
    let work = tempfile::Builder::new().prefix(".upscale-").tempdir_in(&cache)?;
    let mut list = String::new();
    for (number, start) in (0..frames).step_by(CHUNK as usize).enumerate() {
        let progress = start as f32 / frames as f32;
        report(&format!("Upscaling frame {start} of {frames}"), progress);
        let small = work.path().join("small");
        let large = work.path().join("large");
        fs::create_dir(&small)?;
        fs::create_dir(&large)?;
        let mut extract = media::ffmpeg();
        extract.args(["-v", "error", "-nostdin", "-i"]).arg(video).args([
            "-an",
            "-vf",
            &format!("fps={fps},trim=start_frame={start}:end_frame={},setpts=PTS-STARTPTS", start + CHUNK),
            "-pix_fmt",
            "rgb24",
        ]);
        extract.arg(small.join("%06d.png"));
        media::run(extract, cancel, None, |_| {})?;
        if fs::read_dir(&small)?.next().is_none() {
            fs::remove_dir(&small)?;
            fs::remove_dir(&large)?;
            break;
        }
        esrgan(&small, &large, detail, cancel)?;
        let name = format!("part{number}.mkv");
        let mut encode = media::ffmpeg();
        encode
            .args(["-v", "error", "-nostdin", "-y", "-framerate", &fps.to_string(), "-i"])
            .arg(large.join("%06d.png"))
            .args([
                "-vf",
                &format!("scale={width}:{height}:flags=lanczos:out_color_matrix=bt709:out_range=tv,format=yuv420p"),
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "12",
                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            ])
            .arg(work.path().join(&name));
        media::run(encode, cancel, None, |_| {})?;
        list.push_str(&format!("file '{name}'\n"));
        fs::remove_dir_all(&small)?;
        fs::remove_dir_all(&large)?;
    }
    ensure!(!list.is_empty(), "The video has no readable frames.");
    ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
    report("Joining the upscaled video", 0.98);
    let parts = work.path().join("parts.txt");
    fs::write(&parts, list)?;
    let stem = video.file_stem().unwrap_or_default().to_string_lossy();
    let output = (1..)
        .map(|number| {
            cache.join(if number == 1 {
                format!("{stem} {height}p.mkv")
            } else {
                format!("{stem} {height}p ({number}).mkv")
            })
        })
        .find(|path| !path.exists())
        .expect("Some number is free");
    let joined = work.path().join("joined.mkv");
    let mut join = media::ffmpeg();
    join.args(["-v", "error", "-nostdin", "-y", "-f", "concat", "-safe", "0", "-i"])
        .arg(&parts)
        .arg("-i")
        .arg(video)
        .args(["-map", "0:v:0", "-map", "1:a?", "-c", "copy"])
        .arg(&joined);
    media::run(join, cancel, None, |_| {})?;
    fs::rename(&joined, &output)?;
    Ok(output)
}

/// Estimates how near each part of a picture is. White is near.
pub fn depth_map(picture: &RgbImage) -> Result<GrayImage> {
    static RUNTIME: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    let folder = Tool::Depth.folder()?;
    RUNTIME
        .get_or_init(|| {
            ort::init_from(folder.join("onnxruntime.dll"))
                .map(|runtime| {
                    runtime.commit();
                })
                .map_err(|error| error.to_string())
        })
        .clone()
        .map_err(anyhow::Error::msg)
        .context("The depth tool could not start")?;
    let (width, height) = picture.dimensions();
    // The model reads sides that are a multiple of 14, with the short side near 518.
    let scale = 518.0 / f64::from(width.min(height));
    let side = |side: u32| ((f64::from(side) * scale / 14.0).round() as u32 * 14).clamp(14, 1540);
    let (w, h) = (side(width), side(height));
    let small = image::imageops::resize(picture, w, h, FilterType::CatmullRom);
    let plane = (w * h) as usize;
    let mut input = vec![0.0_f32; plane * 3];
    for (index, pixel) in small.pixels().enumerate() {
        for (channel, (mean, deviation)) in
            [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)].into_iter().enumerate()
        {
            input[channel * plane + index] = (f32::from(pixel[channel]) / 255.0 - mean) / deviation;
        }
    }
    let run = || -> ort::Result<Vec<f32>> {
        let mut session = ort::session::Session::builder()?
            .commit_from_file(folder.join("depth-anything-v2-small.onnx"))?;
        let tensor =
            ort::value::Tensor::from_array(([1_usize, 3, h as usize, w as usize], input))?;
        let outputs = session.run(ort::inputs![tensor])?;
        Ok(outputs[0].try_extract_tensor::<f32>()?.1.to_vec())
    };
    let depth = run().map_err(|error| anyhow::anyhow!("The depth tool stopped: {error}"))?;
    ensure!(depth.len() == plane, "The depth tool sent an unexpected result.");
    let low = depth.iter().copied().fold(f32::INFINITY, f32::min);
    let high = depth.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    ensure!(high > low, "No depth was found in this picture.");
    Ok(GrayImage::from_fn(w, h, |x, y| {
        let value = depth[(y * w + x) as usize];
        Luma([((value - low) / (high - low) * 255.0).round() as u8])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upscaled_sizes_stop_at_4k_and_stay_even() {
        assert_eq!(upscaled_size(1280, 720), Some((2560, 1440)));
        assert_eq!(upscaled_size(2560, 1440), Some((3840, 2160)));
        assert_eq!(upscaled_size(1080, 1920), Some((2160, 3840)));
        assert_eq!(upscaled_size(3840, 2160), None);
        assert_eq!(upscaled_size(333, 101), Some((666, 202)));
    }

    /// Downloads the tools into the local app folder if they are missing.
    #[test]
    #[ignore = "downloads about 190 MB and needs a graphics card"]
    fn downloaded_tools_upscale_and_find_depth() -> Result<()> {
        let cancel = AtomicBool::new(false);
        Tool::Upscaler.install_if_missing(&cancel, |_, _| {})?;
        Tool::Depth.install_if_missing(&cancel, |_, _| {})?;
        let folder = tempfile::tempdir()?;
        let scene = RgbImage::from_fn(320, 180, |x, y| {
            let near = (80..180).contains(&x) && y > 60;
            image::Rgb(if near { [200, 60, 40] } else { [90, 140, (y + 60) as u8] })
        });
        let depth = depth_map(&scene)?;
        assert_eq!(depth.width() % 14, 0);
        let picture = folder.path().join("in.png");
        scene.save(&picture)?;
        let output = folder.path().join("out.png");
        upscale_picture(&picture, &output, Detail::Fast, &cancel)?;
        assert_eq!(image::image_dimensions(&output)?, (640, 360));
        Ok(())
    }
}
