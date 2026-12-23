use anyhow::{Context, Result, ensure};
use image::{GenericImageView, ImageFormat, RgbaImage, imageops::FilterType};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub const CURSOR_ART_REL_PATH: &str = "materials/resonant_kit/custom_cursor.png";
pub const MAX_CURSOR_ART_DIMENSION: u32 = 512;
pub const MAX_CURSOR_ART_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct CursorArtworkInfo {
    pub title: String,
    pub width: u32,
    pub height: u32,
}

fn target_png_path(target_root: &Path) -> PathBuf {
    let assets_candidate = target_root.join("assets").join(CURSOR_ART_REL_PATH);
    if target_root.join("settings.json").is_file() || assets_candidate.parent().is_some_and(|p| p.exists()) {
        assets_candidate
    } else {
        target_root.join(CURSOR_ART_REL_PATH)
    }
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest.parent().context("Invalid cursor artwork target path")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    std::io::Write::write_all(&mut temp, bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(dest)
        .map_err(|err| anyhow::anyhow!("Failed to save cursor artwork: {}", err.error))?;
    Ok(())
}

fn encode_rgba_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut buf, ImageFormat::Png)
        .context("Failed to encode cursor artwork as PNG")?;
    Ok(buf.into_inner())
}

pub fn decode_and_normalize(bytes: &[u8], name: &str) -> Result<(RgbaImage, CursorArtworkInfo)> {
    ensure!(!bytes.is_empty(), "Cursor image file is empty.");
    ensure!(
        bytes.len() as u64 <= MAX_CURSOR_ART_FILE_BYTES,
        "Cursor image exceeds the 16 MiB size limit."
    );
    let decoded = image::load_from_memory(bytes)
        .context("Unsupported or corrupt cursor image. Use a valid PNG, GIF, or JPEG image.")?;
    let (orig_w, orig_h) = decoded.dimensions();
    ensure!(
        orig_w > 0 && orig_h > 0,
        "Cursor image has invalid zero dimensions."
    );
    let resized = if orig_w > MAX_CURSOR_ART_DIMENSION || orig_h > MAX_CURSOR_ART_DIMENSION {
        decoded.resize(
            MAX_CURSOR_ART_DIMENSION,
            MAX_CURSOR_ART_DIMENSION,
            FilterType::Lanczos3,
        )
    } else {
        decoded
    };
    let rgba = resized.to_rgba8();
    let (width, height) = rgba.dimensions();
    let title = name.trim();
    let title = if title.is_empty() {
        "Custom cursor".to_owned()
    } else {
        title.to_owned()
    };
    Ok((
        rgba,
        CursorArtworkInfo {
            title,
            width,
            height,
        },
    ))
}

pub fn import_cursor_artwork(source: &Path, target_root: &Path) -> Result<CursorArtworkInfo> {
    let meta = fs::metadata(source)
        .with_context(|| format!("Reading cursor image {}", source.display()))?;
    ensure!(meta.is_file(), "Cursor artwork path must be a file.");
    ensure!(
        meta.len() <= MAX_CURSOR_ART_FILE_BYTES,
        "Cursor image exceeds the 16 MiB size limit."
    );
    let bytes = fs::read(source)
        .with_context(|| format!("Reading cursor image {}", source.display()))?;
    let title = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Custom cursor");
    let (rgba, info) = decode_and_normalize(&bytes, title)?;
    let png_bytes = encode_rgba_png(&rgba)?;
    let dest = target_png_path(target_root);
    write_atomic(&dest, &png_bytes)?;
    Ok(info)
}

pub fn write_placeholder(target_root: &Path) -> Result<()> {
    let blank = RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 0]));
    let png_bytes = encode_rgba_png(&blank)?;
    let dest = target_png_path(target_root);
    write_atomic(&dest, &png_bytes)?;
    Ok(())
}

#[cfg(test)]
pub fn validate_packaged_artwork(target_root: &Path) -> Result<(u32, u32)> {
    let dest = target_png_path(target_root);
    ensure!(dest.is_file(), "Packaged cursor artwork is missing.");
    let bytes = fs::read(&dest)?;
    let img = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
        .context("Packaged cursor artwork is not a valid PNG.")?;
    let (w, h) = img.dimensions();
    ensure!(w > 0 && h > 0, "Packaged cursor artwork has zero size.");
    Ok((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_valid_transparent_png_and_reject_corrupt_preserves_previous() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("pointer.png");
        let mut img = RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        img.put_pixel(10, 10, image::Rgba([255, 120, 40, 220]));
        img.save(&source)?;

        let project = dir.path().join("project");
        fs::create_dir_all(&project)?;
        let info = import_cursor_artwork(&source, &project)?;
        assert_eq!((info.width, info.height), (64, 64));
        let packaged = project.join(CURSOR_ART_REL_PATH);
        let saved_bytes = fs::read(&packaged)?;

        // Delete original source; packaged copy remains valid.
        fs::remove_file(&source)?;
        assert_eq!(validate_packaged_artwork(&project)?, (64, 64));

        // Corrupt import fails without overwriting previous valid packaged artwork.
        let corrupt = dir.path().join("corrupt.png");
        fs::write(&corrupt, b"not a real image")?;
        assert!(import_cursor_artwork(&corrupt, &project).is_err());
        assert_eq!(fs::read(&packaged)?, saved_bytes);

        // Reset writes valid transparent placeholder.
        write_placeholder(&project)?;
        assert_eq!(validate_packaged_artwork(&project)?, (32, 32));
        Ok(())
    }
}
