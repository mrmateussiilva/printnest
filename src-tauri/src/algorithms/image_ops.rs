use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use anyhow::{Context, Result};
use fast_image_resize::images::Image as FirImage;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::{imageops, ImageEncoder, RgbImage, Rgba, RgbaImage};
use imageproc::drawing::{draw_filled_rect_mut, draw_text_mut};
use imageproc::rect::Rect;
use jpeg_encoder::{ColorType, Density, Encoder};
use md5::{Digest, Md5};
use once_cell::sync::Lazy;
use rayon::prelude::*;

use super::classifier::{get_app_config_dir, get_prod_classifier, get_quality_classifier};

pub const VALID_EXT: &[&str] = &["png", "jpg", "jpeg", "webp"];

static SYSTEM_FONT: Lazy<Option<FontArc>> = Lazy::new(|| {
    let candidates = [
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\calibri.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(font) = FontArc::try_from_vec(bytes) {
                return Some(font);
            }
        }
    }
    None
});

pub fn is_valid_image_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VALID_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn cm_to_px(cm: f64, dpi: u32) -> u32 {
    ((cm / 2.54) * dpi as f64).round().max(0.0) as u32
}

pub fn px_to_cm(px: u32, dpi: u32) -> f64 {
    (px as f64 / dpi.max(1) as f64) * 2.54
}

/// Extrai DPI dos metadados (PNG pHYs, JPEG JFIF APP0 ou EXIF) e orientação EXIF.
fn extract_dpi_and_orientation(bytes: &[u8]) -> (f64, u32) {
    let mut orientation = 1u32;
    let mut dpi: Option<f64> = None;

    // 1. Tenta ler EXIF (orientação + XResolution)
    let mut cursor = Cursor::new(bytes);
    if let Ok(exif_data) = exif::Reader::new().read_from_container(&mut cursor) {
        if let Some(field) = exif_data.get_field(exif::Tag::Orientation, exif::In::PRIMARY) {
            if let Some(val) = field.value.get_uint(0) {
                orientation = val;
            }
        }
        if let Some(xres) = exif_data.get_field(exif::Tag::XResolution, exif::In::PRIMARY) {
            if let exif::Value::Rational(ref v) = xres.value {
                if let Some(r) = v.first() {
                    if r.denom > 0 && r.num > 0 {
                        let raw = r.num as f64 / r.denom as f64;
                        let unit = exif_data
                            .get_field(exif::Tag::ResolutionUnit, exif::In::PRIMARY)
                            .and_then(|f| f.value.get_uint(0))
                            .unwrap_or(2);
                        let computed = match unit {
                            3 => raw * 2.54, // pixels per cm -> DPI
                            _ => raw,        // inches
                        };
                        if computed > 1.0 && computed < 10000.0 {
                            dpi = Some(computed);
                        }
                    }
                }
            }
        }
    }

    // 2. Fallback PNG pHYs chunk
    if dpi.is_none() && bytes.len() > 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let mut pos = 8usize;
        while pos + 12 <= bytes.len() {
            let len = u32::from_be_bytes([
                bytes[pos],
                bytes[pos + 1],
                bytes[pos + 2],
                bytes[pos + 3],
            ]) as usize;
            let chunk_type = &bytes[pos + 4..pos + 8];
            let data_start = pos + 8;
            if chunk_type == b"pHYs" && len >= 9 && data_start + 9 <= bytes.len() {
                let x_ppm = u32::from_be_bytes([
                    bytes[data_start],
                    bytes[data_start + 1],
                    bytes[data_start + 2],
                    bytes[data_start + 3],
                ]);
                let unit = bytes[data_start + 8];
                if unit == 1 && x_ppm > 0 {
                    // pixels per meter -> DPI
                    dpi = Some(x_ppm as f64 * 0.0254);
                }
                break;
            }
            if chunk_type == b"IDAT" || chunk_type == b"IEND" {
                break;
            }
            pos = data_start.saturating_add(len).saturating_add(4);
        }
    }

    // 3. Fallback JPEG JFIF APP0
    if dpi.is_none() && bytes.len() > 20 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut pos = 2usize;
        while pos + 4 < bytes.len() {
            if bytes[pos] != 0xFF {
                break;
            }
            let marker = bytes[pos + 1];
            if marker == 0xDA || marker == 0xD9 {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            if seg_len < 2 || pos + 2 + seg_len > bytes.len() {
                break;
            }
            if marker == 0xE0 && seg_len >= 16 && &bytes[pos + 4..pos + 9] == b"JFIF\0" {
                let units = bytes[pos + 11];
                let x_den = u16::from_be_bytes([bytes[pos + 12], bytes[pos + 13]]) as f64;
                if x_den > 0.0 {
                    match units {
                        1 => dpi = Some(x_den),
                        2 => dpi = Some(x_den * 2.54),
                        _ => {}
                    }
                }
                break;
            }
            pos += 2 + seg_len;
        }
    }

    (dpi.unwrap_or(100.0), orientation)
}

fn apply_exif_orientation(img: RgbaImage, orientation: u32) -> RgbaImage {
    match orientation {
        2 => imageops::flip_horizontal(&img),
        3 => imageops::rotate180(&img),
        4 => imageops::flip_vertical(&img),
        5 => imageops::flip_horizontal(&imageops::rotate90(&img)),
        6 => imageops::rotate90(&img),
        7 => imageops::flip_horizontal(&imageops::rotate270(&img)),
        8 => imageops::rotate270(&img),
        _ => img,
    }
}

pub fn load_rgba_with_dpi(path: &Path) -> Result<(RgbaImage, f64)> {
    let bytes = fs::read(path).with_context(|| format!("Falha ao ler arquivo {:?}", path))?;
    let (dpi, orientation) = extract_dpi_and_orientation(&bytes);
    let dyn_img = image::load_from_memory(&bytes)
        .with_context(|| format!("Falha ao decodificar imagem {:?}", path))?;
    let rgba = apply_exif_orientation(dyn_img.to_rgba8(), orientation);
    Ok((rgba, dpi))
}

pub fn prepare_art(path: &Path, threshold: u8) -> Result<RgbaImage> {
    let (raw, dpi) = load_rgba_with_dpi(path)?;
    let normalized = normalize_to_100dpi(raw, dpi);
    Ok(crop_transparent(&remove_background(&normalized, threshold, 18)))
}

pub fn resize_rgba(img: &RgbaImage, new_w: u32, new_h: u32, filter: FilterType) -> RgbaImage {
    let dst_w = new_w.max(1);
    let dst_h = new_h.max(1);
    if img.width() == dst_w && img.height() == dst_h {
        return img.clone();
    }

    let src_fir = match FirImage::from_vec_u8(
        img.width(),
        img.height(),
        img.as_raw().clone(),
        PixelType::U8x4,
    ) {
        Ok(i) => i,
        Err(_) => {
            return imageops::resize(img, dst_w, dst_h, imageops::FilterType::Lanczos3);
        }
    };

    let mut dst_fir = FirImage::new(dst_w, dst_h, PixelType::U8x4);
    let mut resizer = Resizer::new();
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter));

    if resizer.resize(&src_fir, &mut dst_fir, &options).is_ok() {
        if let Some(out) = RgbaImage::from_raw(dst_w, dst_h, dst_fir.into_vec()) {
            return out;
        }
    }

    imageops::resize(img, dst_w, dst_h, imageops::FilterType::Lanczos3)
}

pub fn normalize_to_100dpi(img: RgbaImage, dpi: f64) -> RgbaImage {
    let eff_dpi = if dpi <= 0.0 { 100.0 } else { dpi };
    if eff_dpi.round() as u32 == 100 {
        return img;
    }
    let scale = 100.0 / eff_dpi;
    let new_w = ((img.width() as f64) * scale).round().max(1.0) as u32;
    let new_h = ((img.height() as f64) * scale).round().max(1.0) as u32;
    resize_rgba(&img, new_w, new_h, FilterType::Lanczos3)
}

/// Remove fundo claro conectado às bordas, preservando branco interno da arte.
pub fn remove_background(img: &RgbaImage, threshold: u8, softness: u32) -> RgbaImage {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return img.clone();
    }

    let white_tol = (255u16.saturating_sub(threshold as u16)).max(1) as u8;
    let raw = img.as_raw();
    let n = w * h;

    let mut light_enough = vec![0u8; n];
    let mut candidate = vec![0u8; n];

    for i in 0..n {
        let base = i * 4;
        let r = raw[base];
        let g = raw[base + 1];
        let b = raw[base + 2];
        let a = raw[base + 3];
        let dist_white = (255 - r).max(255 - g).max(255 - b);
        if dist_white <= white_tol {
            light_enough[i] = 1;
            if a > 0 {
                candidate[i] = 1;
            }
        }
    }

    // Flood-fill 4-conexo a partir de toda a borda externa (equivalente a borda artificial 1px)
    let mut connected_bg = vec![0u8; n];
    let mut queue = VecDeque::with_capacity((w + h) * 2);

    let try_seed = |x: usize, y: usize, queue: &mut VecDeque<usize>, visited: &mut [u8]| {
        let idx = y * w + x;
        if candidate[idx] != 0 && visited[idx] == 0 {
            visited[idx] = 1;
            queue.push_back(idx);
        }
    };

    for x in 0..w {
        try_seed(x, 0, &mut queue, &mut connected_bg);
        if h > 1 {
            try_seed(x, h - 1, &mut queue, &mut connected_bg);
        }
    }
    for y in 1..h.saturating_sub(1) {
        try_seed(0, y, &mut queue, &mut connected_bg);
        if w > 1 {
            try_seed(w - 1, y, &mut queue, &mut connected_bg);
        }
    }

    let mut any_bg = !queue.is_empty();
    while let Some(idx) = queue.pop_front() {
        let x = idx % w;
        let y = idx / w;
        if x > 0 {
            let ni = idx - 1;
            if candidate[ni] != 0 && connected_bg[ni] == 0 {
                connected_bg[ni] = 1;
                queue.push_back(ni);
            }
        }
        if x + 1 < w {
            let ni = idx + 1;
            if candidate[ni] != 0 && connected_bg[ni] == 0 {
                connected_bg[ni] = 1;
                queue.push_back(ni);
            }
        }
        if y > 0 {
            let ni = idx - w;
            if candidate[ni] != 0 && connected_bg[ni] == 0 {
                connected_bg[ni] = 1;
                queue.push_back(ni);
            }
        }
        if y + 1 < h {
            let ni = idx + w;
            if candidate[ni] != 0 && connected_bg[ni] == 0 {
                connected_bg[ni] = 1;
                queue.push_back(ni);
            }
        }
    }

    let mut out_raw = raw.clone();
    for i in 0..n {
        if connected_bg[i] != 0 {
            out_raw[i * 4 + 3] = 0;
            any_bg = true;
        }
    }

    if softness > 0 && any_bg {
        // BFS limitado a `softness` pixels a partir da borda do fundo:
        // usa 1 byte/pixel em vez de 8 bytes/pixel (f64) e só visita a faixa de borda!
        let max_d = softness.min(254) as u8;
        let mut dist = vec![255u8; n];
        let mut bfs = VecDeque::new();

        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let idx = row + x;
                if connected_bg[idx] != 0 {
                    dist[idx] = 0;
                    // Só enfileira pixels de fundo que fazem fronteira com foreground
                    let touches_fg = (x > 0 && connected_bg[idx - 1] == 0)
                        || (x + 1 < w && connected_bg[idx + 1] == 0)
                        || (y > 0 && connected_bg[idx - w] == 0)
                        || (y + 1 < h && connected_bg[idx + w] == 0);
                    if touches_fg {
                        bfs.push_back(idx);
                    }
                }
            }
        }

        while let Some(idx) = bfs.pop_front() {
            let d = dist[idx];
            if d >= max_d {
                continue;
            }
            let nd = d + 1;
            let x = idx % w;
            let y = idx / w;
            let neighbors = [
                if x > 0 { Some(idx - 1) } else { None },
                if x + 1 < w { Some(idx + 1) } else { None },
                if y > 0 { Some(idx - w) } else { None },
                if y + 1 < h { Some(idx + w) } else { None },
            ];
            for nb in neighbors.into_iter().flatten() {
                if dist[nb] > nd {
                    dist[nb] = nd;
                    if connected_bg[nb] == 0 && light_enough[nb] != 0 {
                        let factor = (nd as f32 / softness as f32).clamp(0.0, 1.0);
                        let a = out_raw[nb * 4 + 3] as f32;
                        out_raw[nb * 4 + 3] = (a * factor).round().clamp(0.0, 255.0) as u8;
                    }
                    bfs.push_back(nb);
                }
            }
        }
    }

    RgbaImage::from_raw(w as u32, h as u32, out_raw).unwrap()
}

pub fn crop_transparent(img: &RgbaImage) -> RgbaImage {
    let w = img.width();
    let h = img.height();
    let raw = img.as_raw();

    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;

    for y in 0..h {
        let row_offset = (y as usize) * (w as usize) * 4;
        for x in 0..w {
            if raw[row_offset + (x as usize) * 4 + 3] > 0 {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
                found = true;
            }
        }
    }

    if !found {
        return img.clone();
    }

    let cw = max_x - min_x + 1;
    let ch = max_y - min_y + 1;
    if min_x == 0 && min_y == 0 && cw == w && ch == h {
        return img.clone();
    }

    imageops::crop_imm(img, min_x, min_y, cw, ch).to_image()
}

pub fn trim_empty_borders(img: &RgbaImage) -> RgbaImage {
    crop_transparent(img)
}

pub fn rgba_to_white_background(img: &RgbaImage) -> RgbImage {
    let w = img.width();
    let h = img.height();
    let src = img.as_raw();
    let mut dst = vec![255u8; (w as usize) * (h as usize) * 3];

    for i in 0..(w as usize * h as usize) {
        let sb = i * 4;
        let db = i * 3;
        let a = src[sb + 3] as u16;
        if a == 255 {
            dst[db] = src[sb];
            dst[db + 1] = src[sb + 1];
            dst[db + 2] = src[sb + 2];
        } else if a > 0 {
            let ia = 255 - a;
            dst[db] = ((src[sb] as u16 * a + 255 * ia + 127) >> 8) as u8;
            dst[db + 1] = ((src[sb + 1] as u16 * a + 255 * ia + 127) >> 8) as u8;
            dst[db + 2] = ((src[sb + 2] as u16 * a + 255 * ia + 127) >> 8) as u8;
        }
    }

    RgbImage::from_raw(w, h, dst).unwrap()
}

pub fn save_jpeg_with_dpi(img: &RgbImage, path: &Path, dpi: u16, quality: u8) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut encoder = Encoder::new_file(path, quality)
        .with_context(|| format!("Falha ao criar arquivo JPEG {:?}", path))?;
    encoder.set_density(Density::Inch { x: dpi, y: dpi });
    encoder
        .encode(
            img.as_raw(),
            img.width() as u16,
            img.height() as u16,
            ColorType::Rgb,
        )
        .with_context(|| format!("Falha ao codificar JPEG {:?}", path))?;
    Ok(())
}

fn measure_multiline_text(font: &FontArc, scale: PxScale, lines: &[String]) -> (i32, i32, i32) {
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.height() + scaled.line_gap()).ceil() as i32;
    let mut max_w = 0f32;
    for line in lines {
        let mut w = 0f32;
        let mut prev = None;
        for ch in line.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                w += scaled.kern(p, gid);
            }
            w += scaled.h_advance(gid);
            prev = Some(gid);
        }
        if w > max_w {
            max_w = w;
        }
    }
    let total_h = (line_h * lines.len().max(1) as i32).max(1);
    (max_w.ceil() as i32, total_h, line_h.max(1))
}

/// Adiciona rótulo de tipo de produção à imagem (modo externo 1cm ou overlay).
pub fn add_label_to_image(
    img: &RgbaImage,
    text: &str,
    position: &str,
    font_pt: f32,
    date_str: &str,
    text_color: [u8; 4],
) -> RgbaImage {
    let mut lines = vec![text.to_string()];
    if !date_str.trim().is_empty() {
        lines.push(format!("Envio: {}", date_str.trim()));
    }

    let is_external = position.starts_with("external_");
    let font_size = if is_external {
        font_pt
    } else {
        font_pt.max((img.height() as f32) * 0.03)
    };

    let (tw, th, line_h) = if let Some(ref font) = *SYSTEM_FONT {
        measure_multiline_text(font, PxScale::from(font_size), &lines)
    } else {
        let max_chars = lines.iter().map(|l| l.len()).max().unwrap_or(4) as i32;
        (max_chars * (font_size as i32 / 2).max(8), (font_size as i32) * lines.len() as i32, font_size as i32)
    };

    let (mut new_img, x, y) = if is_external {
        let mut padding_h = cm_to_px(1.0, 100);
        if !date_str.trim().is_empty() {
            padding_h = padding_h.max((th + 20).max(1) as u32);
        }
        let mut expanded = RgbaImage::from_pixel(img.width(), img.height() + padding_h, Rgba([0, 0, 0, 0]));
        imageops::replace(&mut expanded, img, 0, 0);
        let y_pos = img.height() as i32 + ((padding_h as i32 - th) / 2);
        let x_pos = match position {
            "external_bottom_right" => expanded.width() as i32 - tw - 15,
            "external_bottom_left" => 15,
            _ => (expanded.width() as i32 - tw) / 2,
        };
        (expanded, x_pos.max(8), y_pos.max(5))
    } else {
        let cloned = img.clone();
        let margin_offset = 12i32;
        let (x_pos, y_pos) = match position {
            "overlay_bottom_left" => (margin_offset, cloned.height() as i32 - th - margin_offset),
            "overlay_top_right" => (cloned.width() as i32 - tw - margin_offset, margin_offset),
            "overlay_top_left" => (margin_offset, margin_offset),
            _ => (
                cloned.width() as i32 - tw - margin_offset,
                cloned.height() as i32 - th - margin_offset,
            ),
        };
        (cloned, x_pos.max(8), y_pos.max(5))
    };

    let rect_x = (x - 8).max(0);
    let rect_y = (y - 5).max(0);
    let rect_w = ((tw + 16).max(1) as u32).min(new_img.width().saturating_sub(rect_x as u32));
    let rect_h = ((th + 13).max(1) as u32).min(new_img.height().saturating_sub(rect_y as u32));

    if rect_w > 0 && rect_h > 0 {
        draw_filled_rect_mut(
            &mut new_img,
            Rect::at(rect_x, rect_y).of_size(rect_w, rect_h),
            Rgba([255, 255, 255, 255]),
        );
    }

    if let Some(ref font) = *SYSTEM_FONT {
        let scale = PxScale::from(font_size);
        for (idx, line) in lines.iter().enumerate() {
            draw_text_mut(
                &mut new_img,
                Rgba(text_color),
                x,
                y + (idx as i32) * line_h,
                scale,
                font,
                line,
            );
        }
    }

    new_img
}

#[derive(Clone)]
pub struct LoadedImageItem {
    pub id: usize,
    pub path: PathBuf,
    pub name: String,
    pub image: RgbaImage,
    pub width_cm: f64,
    pub height_cm: f64,
    pub category: String,
    pub category_confidence: f64,
    pub category_alternatives: Vec<(String, f64)>,
    pub quality: String,
    pub quality_confidence: f64,
}

fn cache_key(file: &Path, threshold: u8) -> Result<String> {
    let meta = fs::metadata(file)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let canon = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let raw = format!("{}|{}|{}|{}", canon.display(), meta.len(), mtime, threshold);
    let mut hasher = Md5::new();
    hasher.update(raw.as_bytes());
    Ok(format!("{:x}", hasher.finalize()))
}

pub struct SingleProcessOutput {
    pub item: Option<LoadedImageItem>,
    pub logs: Vec<(String, String)>,
}

fn save_fast_png(img: &RgbaImage, path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(file) = fs::File::create(path) {
        let writer = std::io::BufWriter::new(file);
        let enc = PngEncoder::new_with_quality(writer, CompressionType::Fast, PngFilter::NoFilter);
        let _ = enc.write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        );
    }
}

pub fn process_single_image(
    id: usize,
    file: &Path,
    max_width_px: u32,
    threshold: u8,
    cache_dir: &Path,
) -> SingleProcessOutput {
    let mut logs = Vec::new();
    let filename = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("imagem")
        .to_string();

    let key = cache_key(file, threshold).ok();
    let cached_png = key.as_ref().map(|k| cache_dir.join(format!("{}_v2.png", k)));

    let processed_img = if let Some(ref cpath) = cached_png {
        if cpath.exists() {
            match image::open(cpath) {
                Ok(im) => Some(im.to_rgba8()),
                Err(_) => None,
            }
        } else {
            None
        }
    } else {
        None
    };

    let im = match processed_img {
        Some(cached) => cached,
        None => {
            let cropped = match prepare_art(file, threshold) {
                Ok(v) => v,
                Err(e) => {
                    logs.push((format!("  ✗ Erro ao abrir '{}': {}\n", filename, e), "err".into()));
                    return SingleProcessOutput { item: None, logs };
                }
            };
            // Salva cache no SSD local (apenas para imagens <= 16 MP para não estourar RAM)
            if let Some(cpath) = cached_png {
                if (cropped.width() as u64) * (cropped.height() as u64) <= 16_000_000 {
                    save_fast_png(&cropped, &cpath);
                }
            }
            cropped
        }
    };

    if im.width() > max_width_px {
        logs.push((
            format!(
                "  ⚠  '{}' ({:.1}cm) é mais larga que a área útil do rolo ({:.1}cm)!\n",
                filename,
                px_to_cm(im.width(), 100),
                px_to_cm(max_width_px, 100)
            ),
            "warn".into(),
        ));
    }

    // Classificação em paralelo real usando READ lock (sem fila entre threads!)
    let prod_res = {
        let cls = get_prod_classifier().read().unwrap();
        cls.classify_with_details(&im, Some(&filename))
    };
    let qual_res = {
        let cls = get_quality_classifier().read().unwrap();
        cls.classify_with_details(&im, Some(&filename))
    };

    let width_cm = px_to_cm(im.width(), 100);
    let height_cm = px_to_cm(im.height(), 100);

    logs.push((
        format!(
            "  ✓ {}  ({:.1}×{:.1}cm)  [{} {:.0}%]  ★ [{}]\n",
            filename,
            width_cm,
            height_cm,
            prod_res.category,
            prod_res.confidence_pct,
            qual_res.category
        ),
        "muted".into(),
    ));

    SingleProcessOutput {
        item: Some(LoadedImageItem {
            id,
            path: file.to_path_buf(),
            name: filename,
            image: im,
            width_cm,
            height_cm,
            category: prod_res.category,
            category_confidence: prod_res.confidence_pct,
            category_alternatives: prod_res.alternatives,
            quality: qual_res.category,
            quality_confidence: qual_res.confidence_pct,
        }),
        logs,
    }
}

pub fn process_images_folder<F>(
    folder: &Path,
    max_width_px: u32,
    threshold: u8,
    cancel: &AtomicBool,
    mut log_fn: F,
) -> Vec<LoadedImageItem>
where
    F: FnMut(&str, &str),
{
    let mut files: Vec<PathBuf> = match fs::read_dir(folder) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_valid_image_ext(p))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                !name.starts_with('.') && !name.contains("_debug_")
            })
            .collect(),
        Err(e) => {
            log_fn(&format!("✗ Erro ao listar pasta: {}\n", e), "err");
            return Vec::new();
        }
    };

    files.sort();

    if files.is_empty() {
        log_fn("⚠ Nenhuma imagem compatível encontrada na pasta.\n", "warn");
        return Vec::new();
    }

    log_fn(
        &format!("Encontradas {} imagens. Pré-processando em paralelo (Rust + Rayon)...\n", files.len()),
        "info",
    );

    // Garante que os classificadores estejam treinados/carregados antes do par_iter
    {
        let mut prod = get_prod_classifier().write().unwrap();
        if !prod.trained {
            prod.train(false);
        }
    }
    {
        let mut qual = get_quality_classifier().write().unwrap();
        if !qual.trained {
            qual.train(false);
        }
    }

    // Cache no SSD local (evita gravação lenta de PNGs pesados na rede Z:\)
    let cache_dir = get_app_config_dir().join("img_cache");

    let outputs: Vec<SingleProcessOutput> = files
        .par_iter()
        .enumerate()
        .map(|(idx, path)| {
            if cancel.load(Ordering::Relaxed) {
                return SingleProcessOutput {
                    item: None,
                    logs: Vec::new(),
                };
            }
            process_single_image(idx, path, max_width_px, threshold, &cache_dir)
        })
        .collect();

    let mut items = Vec::with_capacity(outputs.len());
    for out in outputs {
        for (msg, lvl) in out.logs {
            log_fn(&msg, &lvl);
        }
        if let Some(mut item) = out.item {
            item.id = items.len();
            items.push(item);
        }
    }

    log_fn(
        &format!("✓ {} imagens prontas para montagem.\n", items.len()),
        "ok",
    );
    items
}
