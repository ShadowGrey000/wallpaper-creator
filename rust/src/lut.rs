use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, write::ZlibEncoder};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub const LUT_REL_PATH: &str = "materials/resonant_kit/effects/lut_table.png";
pub const DEFAULT_LUT_SIZE: usize = 17;

#[derive(Clone, Debug)]
pub struct Lut3d {
    pub title: String,
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    pub data: Vec<[f32; 3]>,
}

fn supported_color_space(raw: &str) -> bool {
    let norm = raw.trim().to_ascii_lowercase().replace([' ', '-', '_'], "");
    norm.is_empty() || matches!(norm.as_str(), "srgb" | "rec709" | "bt709" | "linear709")
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(payload);
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(tag);
    buf.extend_from_slice(payload);
    out.extend_from_slice(&crc32(&buf).to_be_bytes());
}

impl Lut3d {
    pub fn identity(size: usize) -> Result<Self> {
        ensure!(
            (2..=65).contains(&size),
            "LUT_3D_SIZE must be between 2 and 65."
        );
        let denom = (size - 1) as f32;
        let mut data = Vec::with_capacity(size * size * size);
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    data.push([r as f32 / denom, g as f32 / denom, b as f32 / denom]);
                }
            }
        }
        Ok(Self {
            title: format!("Identity ({size}x{size}x{size})"),
            size,
            domain_min: [0.0, 0.0, 0.0],
            domain_max: [1.0, 1.0, 1.0],
            data,
        })
    }

    pub fn parse_cube(text: &str) -> Result<Self> {
        let mut title = String::from("Custom LUT");
        let mut size: Option<usize> = None;
        let mut domain_min = [0.0_f32, 0.0, 0.0];
        let mut domain_max = [1.0_f32, 1.0, 1.0];
        let mut data = Vec::new();

        for (line_no, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line_num = line_no + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(comment) = trimmed.strip_prefix('#') {
                let c = comment.trim();
                if let Some(rest) = c
                    .strip_prefix("COLOR_SPACE")
                    .or_else(|| c.strip_prefix("color_space"))
                {
                    let cs = rest.trim().trim_start_matches(':').trim().trim_matches('"');
                    ensure!(
                        supported_color_space(cs),
                        "Unsupported LUT color space '{cs}'. Only SDR sRGB / Rec.709 LUTs are supported."
                    );
                }
                continue;
            }

            let line = trimmed.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            let keyword = parts[0].to_ascii_uppercase();
            match keyword.as_str() {
                "TITLE" => {
                    let rest = line[parts[0].len()..].trim().trim_matches('"');
                    if !rest.is_empty() {
                        title = rest.to_owned();
                    }
                }
                "LUT_1D_SIZE" => {
                    bail!(
                        "Only 3D .cube LUTs (LUT_3D_SIZE) are supported (found LUT_1D_SIZE on line {line_num})."
                    );
                }
                "LUT_3D_SIZE" => {
                    ensure!(size.is_none(), "Duplicate LUT_3D_SIZE on line {line_num}.");
                    ensure!(parts.len() == 2, "Invalid LUT_3D_SIZE on line {line_num}.");
                    let parsed: usize = parts[1]
                        .parse()
                        .with_context(|| format!("Invalid LUT_3D_SIZE on line {line_num}"))?;
                    ensure!(
                        (2..=65).contains(&parsed),
                        "LUT_3D_SIZE {parsed} is outside the supported range 2..=65."
                    );
                    size = Some(parsed);
                    data.reserve(parsed * parsed * parsed);
                }
                "DOMAIN_MIN" | "DOMAIN_MAX" => {
                    ensure!(parts.len() == 4, "Invalid {keyword} on line {line_num}.");
                    let mut vals = [0.0_f32; 3];
                    for (i, token) in parts[1..4].iter().enumerate() {
                        let v: f32 = token.parse().with_context(|| {
                            format!("Invalid {keyword} value on line {line_num}")
                        })?;
                        ensure!(
                            v.is_finite(),
                            "Non-finite {keyword} value on line {line_num}."
                        );
                        vals[i] = v;
                    }
                    if keyword == "DOMAIN_MIN" {
                        domain_min = vals;
                    } else {
                        domain_max = vals;
                    }
                }
                "COLOR_SPACE" => {
                    let cs = line[parts[0].len()..].trim().trim_matches('"');
                    ensure!(
                        supported_color_space(cs),
                        "Unsupported LUT color space '{cs}'. Only SDR sRGB / Rec.709 LUTs are supported."
                    );
                }
                "LUT_3D_INPUT_RANGE" => {
                    ensure!(
                        parts.len() == 3,
                        "Invalid LUT_3D_INPUT_RANGE on line {line_num}."
                    );
                    let lo: f32 = parts[1].parse().context("Invalid LUT_3D_INPUT_RANGE min")?;
                    let hi: f32 = parts[2].parse().context("Invalid LUT_3D_INPUT_RANGE max")?;
                    ensure!(
                        lo.is_finite() && hi.is_finite() && lo < hi,
                        "Invalid LUT_3D_INPUT_RANGE."
                    );
                    domain_min = [lo; 3];
                    domain_max = [hi; 3];
                }
                _ => {
                    ensure!(
                        parts.len() == 3,
                        "Malformed LUT line {line_num}: expected 3 RGB values."
                    );
                    let mut rgb = [0.0_f32; 3];
                    for (i, token) in parts.iter().enumerate() {
                        let v: f32 = token
                            .parse()
                            .with_context(|| format!("Invalid RGB value on line {line_num}"))?;
                        ensure!(v.is_finite(), "Non-finite RGB value on line {line_num}.");
                        rgb[i] = v;
                    }
                    data.push(rgb);
                }
            }
        }

        let size = size.context("Missing LUT_3D_SIZE header.")?;
        for i in 0..3 {
            ensure!(
                domain_min[i] < domain_max[i],
                "Invalid domain range: DOMAIN_MIN must be less than DOMAIN_MAX."
            );
        }
        let expected = size * size * size;
        ensure!(
            data.len() == expected,
            "Expected {expected} RGB entries for {size}x{size}x{size} LUT, found {}.",
            data.len()
        );
        Ok(Self {
            title,
            size,
            domain_min,
            domain_max,
            data,
        })
    }

    pub fn sample(&self, rgb: [f32; 3]) -> [f32; 3] {
        let max_idx = (self.size - 1) as f32;
        let norm = |c: usize| -> f32 {
            let span = (self.domain_max[c] - self.domain_min[c]).max(f32::EPSILON);
            ((rgb[c] - self.domain_min[c]) / span).clamp(0.0, 1.0) * max_idx
        };
        let r = norm(0);
        let g = norm(1);
        let b = norm(2);

        let r0 = r.floor() as usize;
        let g0 = g.floor() as usize;
        let b0 = b.floor() as usize;
        let r1 = (r0 + 1).min(self.size - 1);
        let g1 = (g0 + 1).min(self.size - 1);
        let b1 = (b0 + 1).min(self.size - 1);
        let fr = r - r0 as f32;
        let fg = g - g0 as f32;
        let fb = b - b0 as f32;

        let at = |ri: usize, gi: usize, bi: usize| -> [f32; 3] {
            self.data[(bi * self.size + gi) * self.size + ri]
        };
        let lerp = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };

        let c000 = at(r0, g0, b0);
        let c100 = at(r1, g0, b0);
        let c010 = at(r0, g1, b0);
        let c110 = at(r1, g1, b0);
        let c001 = at(r0, g0, b1);
        let c101 = at(r1, g0, b1);
        let c011 = at(r0, g1, b1);
        let c111 = at(r1, g1, b1);

        let c00 = lerp(c000, c100, fr);
        let c10 = lerp(c010, c110, fr);
        let c01 = lerp(c001, c101, fr);
        let c11 = lerp(c011, c111, fr);
        let c0 = lerp(c00, c10, fg);
        let c1 = lerp(c01, c11, fg);
        lerp(c0, c1, fb)
    }

    pub fn encode_strip_png(&self) -> Result<Vec<u8>> {
        let size = self.size;
        let width = (size * size) as u32;
        let height = size as u32;
        let row_bytes = 1 + (width as usize) * 3;
        let mut raw = Vec::with_capacity(row_bytes * height as usize);

        for g in 0..size {
            raw.push(0); // filter type None
            for b in 0..size {
                for r in 0..size {
                    let rgb = self.data[(b * size + g) * size + r];
                    raw.push((rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8);
                    raw.push((rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8);
                    raw.push((rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            }
        }

        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&raw)?;
        let idat = encoder.finish()?;

        let mut png = Vec::with_capacity(64 + idat.len());
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.push(8); // bit depth
        ihdr.push(2); // color type: RGB
        ihdr.push(0); // compression
        ihdr.push(0); // filter
        ihdr.push(0); // interlace
        png_chunk(&mut png, b"IHDR", &ihdr);
        png_chunk(&mut png, b"IDAT", &idat);
        png_chunk(&mut png, b"IEND", &[]);
        Ok(png)
    }
}

impl Lut3d {
    /// Reads the strip texture a project or kit currently renders with.
    pub fn load(target_root: &Path) -> Result<Self> {
        let image = image::open(target_png_path(target_root))
            .context("Reading the active LUT texture")?
            .to_rgb8();
        let size = image.height() as usize;
        ensure!(
            image.width() as usize == size * size,
            "The LUT texture has an unexpected shape."
        );
        let mut lut = Self::identity(size)?;
        for (index, value) in lut.data.iter_mut().enumerate() {
            let (r, g, b) = (index % size, index / size % size, index / (size * size));
            let pixel = image.get_pixel((b * size + r) as u32, g as u32);
            *value = pixel.0.map(|channel| f32::from(channel) / 255.0);
        }
        Ok(lut)
    }
}

pub fn target_png_path(target_root: &Path) -> PathBuf {
    if target_root.join("project.json").is_file() && !target_root.join("assets").is_dir() {
        target_root.join(LUT_REL_PATH)
    } else {
        target_root.join("assets").join(LUT_REL_PATH)
    }
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest
        .parent()
        .context("LUT output path has no parent directory.")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(dest)
        .with_context(|| format!("Saving LUT texture to {}", dest.display()))?;
    Ok(())
}

pub fn import_cube(cube_path: &Path, target_root: &Path) -> Result<Lut3d> {
    let meta = fs::metadata(cube_path)
        .with_context(|| format!("Reading LUT file {}", cube_path.display()))?;
    ensure!(
        meta.len() <= 24 * 1024 * 1024,
        "LUT file exceeds 24 MiB limit."
    );
    let text = fs::read_to_string(cube_path)
        .with_context(|| format!("Reading LUT file {}", cube_path.display()))?;
    let lut = Lut3d::parse_cube(&text)?;
    let png = lut.encode_strip_png()?;
    write_atomic(&target_png_path(target_root), &png)?;
    Ok(lut)
}

pub fn write_identity(target_root: &Path, size: usize) -> Result<Lut3d> {
    let lut = Lut3d::identity(size)?;
    let png = lut.encode_strip_png()?;
    write_atomic(&target_png_path(target_root), &png)?;
    Ok(lut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cube(size: usize, transform: impl Fn(f32, f32, f32) -> [f32; 3]) -> String {
        let mut s = format!("TITLE \"Test LUT\"\nLUT_3D_SIZE {size}\n");
        let denom = (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    let out = transform(r as f32 / denom, g as f32 / denom, b as f32 / denom);
                    s.push_str(&format!("{:.6} {:.6} {:.6}\n", out[0], out[1], out[2]));
                }
            }
        }
        s
    }

    #[test]
    fn identity_lut_preserves_chart_and_encodes_png() -> Result<()> {
        let lut = Lut3d::identity(17)?;
        let levels = [0.0_f32, 0.25, 0.5, 0.75, 1.0];
        for &r in &levels {
            for &g in &levels {
                for &b in &levels {
                    let out = lut.sample([r, g, b]);
                    assert!((out[0] - r).abs() < 1e-6);
                    assert!((out[1] - g).abs() < 1e-6);
                    assert!((out[2] - b).abs() < 1e-6);
                }
            }
        }
        let png = lut.encode_strip_png()?;
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert_eq!((w, h), (289, 17));
        Ok(())
    }

    #[test]
    fn malformed_or_unsupported_cube_preserves_previous_valid_png() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let valid = write_identity(dir.path(), 17)?;
        assert_eq!(valid.size, 17);
        let dest = target_png_path(dir.path());
        let original_bytes = fs::read(&dest)?;

        // Import valid inverted cube
        let inv_file = dir.path().join("inv.cube");
        fs::write(
            &inv_file,
            make_cube(2, |r, g, b| [1.0 - r, 1.0 - g, 1.0 - b]),
        )?;
        let inv = import_cube(&inv_file, dir.path())?;
        assert_eq!(inv.size, 2);
        let inv_bytes = fs::read(&dest)?;
        assert_ne!(inv_bytes, original_bytes);
        let sampled = inv.sample([0.2, 0.4, 0.8]);
        assert!((sampled[0] - 0.8).abs() < 1e-5);
        assert!((sampled[1] - 0.6).abs() < 1e-5);
        assert!((sampled[2] - 0.2).abs() < 1e-5);

        let bad_cases = [
            "LUT_1D_SIZE 4\n0 0 0\n",
            "LUT_3D_SIZE 1\n0 0 0\n",
            "LUT_3D_SIZE 128\n",
            "LUT_3D_SIZE 2\n0 0 0\n1 1 1\n", // truncated rows
            "LUT_3D_SIZE 2\nDOMAIN_MIN 1 1 1\nDOMAIN_MAX 0 0 0\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
            "# COLOR_SPACE ACEScg\nLUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
            "# COLOR_SPACE PQ\nLUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
            "LUT_3D_SIZE 2\nNaN 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
        ];
        for (idx, content) in bad_cases.iter().enumerate() {
            let bad = dir.path().join(format!("bad-{idx}.cube"));
            fs::write(&bad, content)?;
            assert!(
                import_cube(&bad, dir.path()).is_err(),
                "Case {idx} should have failed"
            );
            assert_eq!(
                fs::read(&dest)?,
                inv_bytes,
                "Previous LUT overwritten on case {idx}"
            );
        }
        Ok(())
    }
}
