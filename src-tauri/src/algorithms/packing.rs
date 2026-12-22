use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use image::{imageops, Rgba, RgbaImage};
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rayon::prelude::*;

use super::image_ops::trim_empty_borders;

/// Matriz binária compactada em palavras u64 (64 pixels por instrução CPU).
#[derive(Clone)]
pub struct BitGrid {
    pub w: usize,
    pub h: usize,
    pub stride: usize, // palavras u64 por linha
    pub words: Vec<u64>,
}

impl BitGrid {
    pub fn new(w: usize, h: usize) -> Self {
        let stride = (w + 63) / 64;
        Self {
            w,
            h,
            stride,
            words: vec![0u64; stride * h],
        }
    }

    pub fn ensure_height(&mut self, min_h: usize) {
        if min_h <= self.h {
            return;
        }
        let new_h = (min_h + 2048).max(self.h * 2);
        self.words.resize(self.stride * new_h, 0);
        self.h = new_h;
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize) {
        self.words[y * self.stride + (x >> 6)] |= 1u64 << (x & 63);
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.w || y >= self.h {
            return false;
        }
        (self.words[y * self.stride + (x >> 6)] & (1u64 << (x & 63))) != 0
    }

    pub fn from_alpha(img: &RgbaImage) -> (Self, usize) {
        let w = img.width() as usize;
        let h = img.height() as usize;
        let mut grid = Self::new(w, h);
        let raw = img.as_raw();
        let mut area = 0usize;
        for y in 0..h {
            let row_off = y * w * 4;
            let dst_off = y * grid.stride;
            for x in 0..w {
                if raw[row_off + x * 4 + 3] > 0 {
                    grid.words[dst_off + (x >> 6)] |= 1u64 << (x & 63);
                    area += 1;
                }
            }
        }
        (grid, area)
    }

    pub fn downscale(&self, scale: usize) -> Self {
        let sw = (self.w / scale).max(1);
        let sh = (self.h / scale).max(1);
        let mut out = Self::new(sw, sh);
        for y in 0..self.h {
            let sy = (y / scale).min(sh - 1);
            let row_off = y * self.stride;
            for wi in 0..self.stride {
                let mut w_bits = self.words[row_off + wi];
                while w_bits != 0 {
                    let tz = w_bits.trailing_zeros() as usize;
                    let x = wi * 64 + tz;
                    if x < self.w {
                        let sx = (x / scale).min(sw - 1);
                        out.set(sx, sy);
                    }
                    w_bits &= w_bits - 1;
                }
            }
        }
        out
    }

    /// Verifica colisão bit-a-bit (64 pixels por iteração).
    #[inline]
    pub fn collides(&self, mask: &BitGrid, x: isize, y: isize, max_occ_y: usize) -> bool {
        if y >= max_occ_y as isize {
            return false;
        }
        if x < 0 || y < 0 {
            return true;
        }
        let ux = x as usize;
        let uy = y as usize;
        if ux + mask.w > self.w || uy + mask.h > self.h {
            return true;
        }
        let check_h = mask.h.min(max_occ_y.saturating_sub(uy));
        if check_h == 0 {
            return false;
        }

        let word_off = ux >> 6;
        let bit_shift = ux & 63;

        if bit_shift == 0 {
            for r in 0..check_h {
                let occ_row = &self.words[(uy + r) * self.stride + word_off..];
                let m_row = &mask.words[r * mask.stride..(r + 1) * mask.stride];
                for (j, &mw) in m_row.iter().enumerate() {
                    if (mw & occ_row[j]) != 0 {
                        return true;
                    }
                }
            }
        } else {
            let inv_shift = 64 - bit_shift;
            for r in 0..check_h {
                let occ_row = &self.words[(uy + r) * self.stride..];
                let m_row = &mask.words[r * mask.stride..(r + 1) * mask.stride];
                for (j, &mw) in m_row.iter().enumerate() {
                    if mw == 0 {
                        continue;
                    }
                    let lo = mw << bit_shift;
                    if (lo & occ_row[word_off + j]) != 0 {
                        return true;
                    }
                    let hi = mw >> inv_shift;
                    if hi != 0 && (word_off + j + 1) < self.stride {
                        if (hi & occ_row[word_off + j + 1]) != 0 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Estampa `mask` (já dilatada ou normal) na posição `(x, y)` usando OR bit-a-bit.
    pub fn stamp_or(&mut self, mask: &BitGrid, x: isize, y: isize) {
        let bit_shift_base = x.rem_euclid(64) as usize;
        for r in 0..mask.h {
            let dy = y + r as isize;
            if dy < 0 || dy as usize >= self.h {
                continue;
            }
            let uy = dy as usize;
            let dst_base = uy * self.stride;
            let src_base = r * mask.stride;
            if x >= 0 {
                let ux = x as usize;
                let word_off = ux >> 6;
                if bit_shift_base == 0 {
                    for j in 0..mask.stride {
                        let di = word_off + j;
                        if di < self.stride {
                            self.words[dst_base + di] |= mask.words[src_base + j];
                        }
                    }
                } else {
                    let inv = 64 - bit_shift_base;
                    for j in 0..mask.stride {
                        let mw = mask.words[src_base + j];
                        if mw == 0 {
                            continue;
                        }
                        let di = word_off + j;
                        if di < self.stride {
                            self.words[dst_base + di] |= mw << bit_shift_base;
                        }
                        if di + 1 < self.stride {
                            self.words[dst_base + di + 1] |= mw >> inv;
                        }
                    }
                }
            } else {
                // Caso raro quando x < 0 (dilatação encostando na borda esquerda)
                for c in 0..mask.w {
                    if mask.get(c, r) {
                        let dx = x + c as isize;
                        if dx >= 0 && (dx as usize) < self.w {
                            self.set(dx as usize, uy);
                        }
                    }
                }
            }
        }
    }

    pub fn any_in_rows(&self, max_y: usize) -> bool {
        let limit = max_y.min(self.h) * self.stride;
        self.words[..limit].iter().any(|&w| w != 0)
    }

    /// Dilatação rápida 100% bit-a-bit (0 alocação f64, ~32x menos RAM que distance_transform).
    pub fn dilate_circular(&self, radius: usize) -> BitGrid {
        if radius == 0 {
            return self.clone();
        }
        let pad = radius;
        let nw = self.w + 2 * pad;
        let nh = self.h + 2 * pad;

        // 1. Copia deslocada por (pad, pad)
        let mut horiz = BitGrid::new(nw, nh);
        horiz.stamp_or(self, pad as isize, pad as isize);

        // 2. Dilatação horizontal por shifts de potências de 2 (O(log(radius)) passadas bit-a-bit)
        let mut step = 1usize;
        let mut rem = radius;
        while rem > 0 {
            let s = step.min(rem);
            let mut next = horiz.clone();
            for r in 0..nh {
                let row_off = r * horiz.stride;
                let word_s = s >> 6;
                let bit_s = s & 63;
                for j in 0..horiz.stride {
                    let w = horiz.words[row_off + j];
                    if w == 0 {
                        continue;
                    }
                    // Shift para a direita (+s)
                    let rj = j + word_s;
                    if bit_s == 0 {
                        if rj < horiz.stride {
                            next.words[row_off + rj] |= w;
                        }
                    } else {
                        if rj < horiz.stride {
                            next.words[row_off + rj] |= w << bit_s;
                        }
                        if rj + 1 < horiz.stride {
                            next.words[row_off + rj + 1] |= w >> (64 - bit_s);
                        }
                    }
                    // Shift para a esquerda (-s)
                    if bit_s == 0 {
                        if j >= word_s {
                            next.words[row_off + j - word_s] |= w;
                        }
                    } else {
                        if j >= word_s {
                            next.words[row_off + j - word_s] |= w >> bit_s;
                        }
                        if j >= word_s + 1 {
                            next.words[row_off + j - word_s - 1] |= w << (64 - bit_s);
                        }
                    }
                }
            }
            horiz = next;
            rem -= s;
            step *= 2;
        }

        // 3. Dilatação vertical por OR de linhas (O(log(radius)) passadas)
        let mut vert = horiz;
        let mut vstep = 1usize;
        let mut vrem = radius;
        while vrem > 0 {
            let s = vstep.min(vrem);
            let mut next = vert.clone();
            for r in 0..nh {
                let src_off = r * vert.stride;
                if r + s < nh {
                    let dst_off = (r + s) * vert.stride;
                    for j in 0..vert.stride {
                        next.words[dst_off + j] |= vert.words[src_off + j];
                    }
                }
                if r >= s {
                    let dst_off = (r - s) * vert.stride;
                    for j in 0..vert.stride {
                        next.words[dst_off + j] |= vert.words[src_off + j];
                    }
                }
            }
            vert = next;
            vrem -= s;
            vstep *= 2;
        }

        vert
    }
}

pub fn rotate_image_angle(img: &RgbaImage, angle: i32) -> RgbaImage {
    match angle.rem_euclid(360) {
        0 => img.clone(),
        90 => imageops::rotate270(img), // CCW 90° igual cv2.ROTATE_90_COUNTERCLOCKWISE
        180 => imageops::rotate180(img),
        270 => imageops::rotate90(img), // CW 90° igual cv2.ROTATE_90_CLOCKWISE
        a => rotate_arbitrary_bilinear(img, a as f64),
    }
}

fn rotate_arbitrary_bilinear(img: &RgbaImage, angle_deg_ccw: f64) -> RgbaImage {
    let w = img.width() as f64;
    let h = img.height() as f64;
    let rad = angle_deg_ccw.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();

    let new_w = (w * cos_a.abs() + h * sin_a.abs()).ceil().max(1.0) as u32;
    let new_h = (w * sin_a.abs() + h * cos_a.abs()).ceil().max(1.0) as u32;

    let cx = w * 0.5;
    let cy = h * 0.5;
    let ncx = new_w as f64 * 0.5;
    let ncy = new_h as f64 * 0.5;

    let mut out = RgbaImage::from_pixel(new_w, new_h, Rgba([0, 0, 0, 0]));
    let src_raw = img.as_raw();
    let iw = img.width() as i32;
    let ih = img.height() as i32;

    for dy in 0..new_h {
        let ry = dy as f64 - ncy;
        for dx in 0..new_w {
            let rx = dx as f64 - ncx;
            // Inverso de rotação CCW
            let sx = rx * cos_a - ry * sin_a + cx;
            let sy = rx * sin_a + ry * cos_a + cy;

            let x0 = sx.floor() as i32;
            let y0 = sy.floor() as i32;
            if x0 < 0 || y0 < 0 || x0 + 1 >= iw || y0 + 1 >= ih {
                continue;
            }
            let fx = sx - x0 as f64;
            let fy = sy - y0 as f64;

            let i00 = ((y0 * iw + x0) * 4) as usize;
            let i10 = i00 + 4;
            let i01 = i00 + (iw as usize) * 4;
            let i11 = i01 + 4;

            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;

            let mut px = [0u8; 4];
            for c in 0..4 {
                let v = src_raw[i00 + c] as f64 * w00
                    + src_raw[i10 + c] as f64 * w10
                    + src_raw[i01 + c] as f64 * w01
                    + src_raw[i11 + c] as f64 * w11;
                px[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(dx, dy, Rgba(px));
        }
    }
    out
}

#[derive(Clone)]
pub struct MaskVariant {
    pub target_idx: usize,
    pub original_id: usize,
    pub angle: i32,
    pub mask: BitGrid,
    pub dilated_mask: BitGrid,
    pub scaled_mask: BitGrid,
    pub area: usize,
    pub w: usize,
    pub h: usize,
}

#[derive(Clone)]
pub struct PackedPlacement {
    pub target_idx: usize,
    pub original_id: usize,
    pub angle: i32,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub area: usize,
}

pub struct PackResult {
    pub placements: Vec<PackedPlacement>,
    pub target_members: Vec<Vec<usize>>,
    pub target_images: Vec<RgbaImage>,
    pub final_w: usize,
    pub final_h: usize,
    pub useful_area_px: usize,
}

fn prepare_mask_variants(
    target_idx: usize,
    original_id: usize,
    img: &RgbaImage,
    usable_width: usize,
    spacing: usize,
    allow_rotate: bool,
    performance_mode: &str,
    scale: usize,
) -> Vec<MaskVariant> {
    let trimmed = trim_empty_borders(img);
    let mut angles = vec![0i32];
    if allow_rotate {
        match performance_mode {
            "fast" => angles.push(90),
            "quality" => angles.extend_from_slice(&[90, 270, 15, -15, 30, -30, 45, -45, 60, -60, 75, -75]),
            _ => angles.extend_from_slice(&[90, 270]),
        }
    }

    let mut variants = Vec::new();
    let mut seen: HashSet<(usize, usize, usize)> = HashSet::new();

    for angle in angles {
        let variant_img = if angle == 0 {
            trimmed.clone()
        } else {
            trim_empty_borders(&rotate_image_angle(&trimmed, angle))
        };
        let w = variant_img.width() as usize;
        let h = variant_img.height() as usize;
        if w == 0 || h == 0 || w > usable_width {
            continue;
        }
        let (mask, area) = BitGrid::from_alpha(&variant_img);
        // Libera variant_img imediatamente — só guardamos a máscara de 1 bit/pixel!
        drop(variant_img);
        if area == 0 || !seen.insert((w, h, area)) {
            continue;
        }
        let scaled_mask = mask.downscale(scale);
        let dilated_mask = if spacing > 0 {
            mask.dilate_circular(spacing)
        } else {
            mask.clone()
        };

        variants.push(MaskVariant {
            target_idx,
            original_id,
            angle,
            mask,
            dilated_mask,
            scaled_mask,
            area,
            w,
            h,
        });
    }

    variants.sort_by(|a, b| (b.area, b.h, b.w).cmp(&(a.area, a.h, a.w)));
    variants
}

fn fast_score_contact(
    occ: &BitGrid,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    spacing: usize,
    margin: usize,
    max_width: usize,
) -> (i64, i64) {
    let y0 = y.saturating_sub(spacing + 2);
    let y1 = (y + h + spacing + 2).min(occ.h);
    let x0 = x.saturating_sub(spacing + 2);
    let x1 = (x + w + spacing + 2).min(occ.w);

    let mut raw_contact = 0i64;
    let w0 = x0 >> 6;
    let w1 = (x1.saturating_sub(1)) >> 6;
    for r in y0..y1 {
        let row_off = r * occ.stride;
        for wi in w0..=w1.min(occ.stride.saturating_sub(1)) {
            raw_contact += occ.words[row_off + wi].count_ones() as i64;
        }
    }

    let mut sides = 0i64;
    if x <= margin {
        sides += 1;
    } else if occ.get(x.saturating_sub(spacing + 2), y + h / 2) {
        sides += 1;
    }
    if x + w >= max_width.saturating_sub(margin) {
        sides += 1;
    } else if occ.get((x + w + spacing + 2).min(occ.w.saturating_sub(1)), y + h / 2) {
        sides += 1;
    }
    if y <= margin {
        sides += 1;
    } else if occ.get(x + w / 2, y.saturating_sub(spacing + 2)) {
        sides += 1;
    }

    let pocket_bonus = if sides >= 3 {
        2
    } else if sides == 2 {
        1
    } else {
        0
    };
    (raw_contact, pocket_bonus)
}

fn refine_candidate(
    occ: &BitGrid,
    mask: &BitGrid,
    mut x: usize,
    mut y: usize,
    min_x: usize,
    min_y: usize,
    max_occ_y: usize,
    max_width: usize,
) -> (usize, usize) {
    let mut step = 8isize;
    let dirs = [(0isize, -1isize), (-1, 0), (-1, -1), (1, -1)];
    for _ in 0..4 {
        let mut moved = false;
        for (dx, dy) in dirs {
            let nx = x as isize + dx * step;
            let ny = y as isize + dy * step;
            if nx < min_x as isize
                || ny < min_y as isize
                || (nx as usize) + mask.w > max_width
            {
                continue;
            }
            if !occ.collides(mask, nx, ny, max_occ_y) {
                x = nx as usize;
                y = ny as usize;
                moved = true;
                break;
            }
        }
        if !moved {
            if step <= 2 {
                break;
            }
            step /= 2;
        }
    }
    (x, y)
}

fn nudge_gravity_full(
    occ: &BitGrid,
    mask: &BitGrid,
    mut x: usize,
    mut y: usize,
    min_x: usize,
    min_y: usize,
    max_occ_y: usize,
    max_width: usize,
) -> (usize, usize) {
    let dirs = [(0isize, -1isize), (-1, 0), (-1, -1), (1, -1)];
    let mut step = 8isize;
    for _ in 0..8 {
        let mut moved = false;
        for (dx, dy) in dirs {
            let nx = x as isize + dx * step;
            let ny = y as isize + dy * step;
            if nx < min_x as isize
                || ny < min_y as isize
                || (nx as usize) + mask.w > max_width
            {
                continue;
            }
            if !occ.collides(mask, nx, ny, max_occ_y) {
                x = nx as usize;
                y = ny as usize;
                moved = true;
                break;
            }
        }
        if !moved {
            if step <= 1 {
                break;
            }
            step /= 2;
        }
    }
    (x, y)
}

fn find_valid_positions(
    occ: &BitGrid,
    scaled_occ: &BitGrid,
    variant: &MaskVariant,
    placed: &[PackedPlacement],
    max_width: usize,
    margin: usize,
    search_h: usize,
    step: usize,
    spacing: usize,
    scale: usize,
    top_k: usize,
) -> Vec<(usize, usize)> {
    let w_m = variant.w;
    let h_m = variant.h;
    if w_m == 0 || h_m == 0 || !occ.any_in_rows(search_h) {
        return vec![(margin, margin)];
    }

    let x_limit = max_width.saturating_sub(margin + w_m);
    let mut results: Vec<(usize, usize)> = Vec::with_capacity(top_k);
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let s_search_h = (search_h / scale).max(1).min(scaled_occ.h);

    // 1. Candidatos de fronteira a partir das peças já posicionadas
    let mut frontier: Vec<(usize, usize)> = Vec::with_capacity(placed.len() * 6 + 4);
    frontier.push((margin, margin));
    for p in placed {
        let rx = p.x + p.w + spacing;
        let by = p.y + p.h + spacing;
        frontier.push((rx, p.y));
        frontier.push((p.x, by));
        frontier.push((rx, by));
        frontier.push((margin, by));
        frontier.push((x_limit, p.y));
        frontier.push((x_limit, by));
    }
    frontier.sort_by_key(|&(x, y)| (y, x));

    for (fx, fy) in frontier {
        if fx < margin || fy < margin || fx > x_limit || fy + h_m > search_h {
            continue;
        }
        if !seen.insert((fx, fy)) {
            continue;
        }
        if scaled_occ.collides(&variant.scaled_mask, (fx / scale) as isize, (fy / scale) as isize, s_search_h) {
            continue;
        }
        if !occ.collides(&variant.mask, fx as isize, fy as isize, search_h) {
            results.push((fx, fy));
            if results.len() >= top_k / 2 {
                break;
            }
        }
    }

    // 2. Varredura coarse-to-fine ultra-rápida usando BitGrid (substitui cv2.matchTemplate)
    if results.len() < top_k {
        let s_margin = margin / scale;
        let s_x_limit = x_limit / scale;
        let s_y_limit = search_h.saturating_sub(h_m) / scale;
        let coarse_step = (step / scale).max(1);

        'outer: for sy in (s_margin..=s_y_limit).step_by(coarse_step) {
            for sx in (s_margin..=s_x_limit).step_by(coarse_step) {
                if scaled_occ.collides(&variant.scaled_mask, sx as isize, sy as isize, s_search_h) {
                    continue;
                }
                let fx = (sx * scale).max(margin).min(x_limit);
                let fy = (sy * scale).max(margin);
                if fy + h_m > search_h || !seen.insert((fx, fy)) {
                    continue;
                }
                if !occ.collides(&variant.mask, fx as isize, fy as isize, search_h) {
                    results.push((fx, fy));
                    if results.len() >= top_k {
                        break 'outer;
                    }
                }
            }
        }
    }

    results
}

fn run_single_pass(
    ordered_variants: &[&Vec<MaskVariant>],
    max_width: usize,
    spacing: usize,
    margin: usize,
    step: usize,
    performance_mode: &str,
    cancel: &AtomicBool,
) -> PackResult {
    let scale = 8usize;
    let est_h: usize = ordered_variants
        .iter()
        .filter_map(|v| v.first().map(|m| m.h + spacing))
        .sum::<usize>()
        .max(2048);

    let mut occ = BitGrid::new(max_width, est_h.min(8192).max(2048));
    let mut scaled_occ = BitGrid::new((max_width / scale).max(1), (occ.h / scale).max(256));
    let mut placed: Vec<PackedPlacement> = Vec::with_capacity(ordered_variants.len());
    let mut max_y_used = margin;
    let top_k = match performance_mode {
        "fast" => 24,
        "quality" => 64,
        _ => 40,
    };

    for variants in ordered_variants {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if variants.is_empty() {
            continue;
        }
        let max_piece_h = variants.iter().map(|v| v.h).max().unwrap_or(0);
        let needed_h = max_y_used + max_piece_h + spacing + margin + 256;
        occ.ensure_height(needed_h);
        scaled_occ.ensure_height((needed_h / scale) + 64);

        let search_h = max_y_used + max_piece_h + spacing + step;
        let mut best: Option<(
            (i32, usize, i32, i64, i64, i32, isize, usize, usize),
            &MaskVariant,
            usize,
            usize,
        )> = None;

        for variant in variants.iter() {
            let candidates = find_valid_positions(
                &occ,
                &scaled_occ,
                variant,
                &placed,
                max_width,
                margin,
                search_h,
                step,
                spacing,
                scale,
                top_k,
            );

            for (fx, fy) in candidates {
                let bottom = fy + variant.h;
                let inc_h = if bottom > max_y_used { 1 } else { 0 };
                let h_inc = bottom.saturating_sub(max_y_used);
                let space_right = max_width.saturating_sub(margin + fx + variant.w);
                let frag = if space_right > 0 && space_right < 50 { 1 } else { 0 };
                let angle_pen = if matches!(variant.angle, 0 | 90 | 270) { 0 } else { 1 };
                let (contact, pocket) =
                    fast_score_contact(&occ, fx, fy, variant.w, variant.h, spacing, margin, max_width);
                let score = (
                    inc_h,
                    h_inc,
                    angle_pen,
                    -pocket,
                    -contact,
                    frag,
                    -(variant.area as isize),
                    fy,
                    bottom,
                );

                if best.as_ref().map(|b| score < b.0).unwrap_or(true) {
                    best = Some((score, variant, fx, fy));
                }
            }
        }

        let (chosen_var, bx, by) = match best {
            Some((_, v, x, y)) => {
                let (rx, ry) = refine_candidate(
                    &occ,
                    &v.mask,
                    x,
                    y,
                    margin,
                    margin,
                    occ.h,
                    max_width.saturating_sub(margin),
                );
                (v, rx, ry)
            }
            None => (&variants[0], margin, max_y_used + spacing),
        };

        let (fx, fy) = nudge_gravity_full(
            &occ,
            &chosen_var.mask,
            bx,
            by,
            margin,
            by.saturating_sub(32).max(margin),
            occ.h,
            max_width.saturating_sub(margin),
        );

        let stamp_x = fx as isize - spacing as isize;
        let stamp_y = fy as isize - spacing as isize;
        occ.stamp_or(&chosen_var.dilated_mask, stamp_x, stamp_y);
        scaled_occ.stamp_or(
            &chosen_var.scaled_mask,
            (fx / scale) as isize,
            (fy / scale) as isize,
        );

        max_y_used = max_y_used.max(fy + chosen_var.h);
        placed.push(PackedPlacement {
            target_idx: chosen_var.target_idx,
            original_id: chosen_var.original_id,
            angle: chosen_var.angle,
            x: fx,
            y: fy,
            w: chosen_var.w,
            h: chosen_var.h,
            area: chosen_var.area,
        });
    }

    let final_h = max_y_used + margin;
    let useful_area_px = placed.iter().map(|p| p.area).sum();
    PackResult {
        target_members: Vec::new(),
        placements: placed,
        target_images: Vec::new(),
        final_w: max_width,
        final_h,
        useful_area_px,
    }
}

fn mutate_order(order: &[usize], rng: &mut impl Rng) -> Vec<usize> {
    let mut out = order.to_vec();
    if out.len() >= 2 {
        let i = rng.gen_range(0..out.len());
        let j = rng.gen_range(0..out.len());
        out.swap(i, j);
    }
    out
}

fn crossover_order(p1: &[usize], p2: &[usize], rng: &mut impl Rng) -> Vec<usize> {
    let n = p1.len();
    if n < 3 {
        return p1.to_vec();
    }
    let mut c1 = rng.gen_range(0..n);
    let mut c2 = rng.gen_range(0..n);
    if c1 > c2 {
        std::mem::swap(&mut c1, &mut c2);
    }
    let mut child = vec![usize::MAX; n];
    let mut used = vec![false; n];
    for i in c1..c2 {
        child[i] = p1[i];
        used[p1[i]] = true;
    }
    let mut p2_idx = 0;
    for i in 0..n {
        if child[i] == usize::MAX {
            while used[p2[p2_idx]] {
                p2_idx += 1;
            }
            child[i] = p2[p2_idx];
            used[p2[p2_idx]] = true;
            p2_idx += 1;
        }
    }
    child
}

fn composite_rgba_onto(dst: &mut RgbaImage, src: &RgbaImage, ox: usize, oy: usize) {
    let dw = dst.width() as usize;
    let dh = dst.height() as usize;
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let dst_raw = dst.as_mut();
    let src_raw = src.as_raw();

    let h_fit = sh.min(dh.saturating_sub(oy));
    let w_fit = sw.min(dw.saturating_sub(ox));
    for r in 0..h_fit {
        let d_row = (oy + r) * dw * 4 + ox * 4;
        let s_row = r * sw * 4;
        for c in 0..w_fit {
            let sb = s_row + c * 4;
            let a = src_raw[sb + 3] as u16;
            if a == 0 {
                continue;
            }
            let db = d_row + c * 4;
            if a == 255 || dst_raw[db + 3] == 0 {
                dst_raw[db] = src_raw[sb];
                dst_raw[db + 1] = src_raw[sb + 1];
                dst_raw[db + 2] = src_raw[sb + 2];
                dst_raw[db + 3] = src_raw[sb + 3];
            } else {
                let ia = 255 - a;
                dst_raw[db] = ((src_raw[sb] as u16 * a + dst_raw[db] as u16 * ia + 127) >> 8) as u8;
                dst_raw[db + 1] =
                    ((src_raw[sb + 1] as u16 * a + dst_raw[db + 1] as u16 * ia + 127) >> 8) as u8;
                dst_raw[db + 2] =
                    ((src_raw[sb + 2] as u16 * a + dst_raw[db + 2] as u16 * ia + 127) >> 8) as u8;
                dst_raw[db + 3] = dst_raw[db + 3].max(src_raw[sb + 3]);
            }
        }
    }
}

/// Tenta unir duas artes (girando a segunda 180°) em um bloco entrelaçado mais compacto.
/// Retorna `Some(par_combinado)` se a área combinada economizar pelo menos 5% de bounding box.
fn create_interlocking_pair(
    img_a: &RgbaImage,
    img_b: &RgbaImage,
    spacing: usize,
    usable_width: usize,
) -> Option<RgbaImage> {
    let a_trim = trim_empty_borders(img_a);
    let b_rot = trim_empty_borders(&rotate_image_angle(img_b, 180));

    let (mask_a, area_a) = BitGrid::from_alpha(&a_trim);
    let (mask_b, area_b) = BitGrid::from_alpha(&b_rot);
    if area_a == 0 || area_b == 0 {
        return None;
    }

    let w_a = mask_a.w;
    let h_a = mask_a.h;
    let w_b = mask_b.w;
    let h_b = mask_b.h;

    let min_x = w_a.saturating_sub(w_b / 2);
    if min_x + w_b > usable_width || w_a > usable_width {
        return None;
    }

    let max_h = h_a.max(h_b) + spacing * 2;
    let max_w = w_a + w_b + spacing * 4;

    let mut occ = BitGrid::new(max_w + 32, max_h + 32);
    let dilated_a = if spacing > 0 {
        mask_a.dilate_circular(spacing)
    } else {
        mask_a
    };
    occ.stamp_or(&dilated_a, -(spacing as isize), -(spacing as isize));

    let low = min_x as isize;
    let high = (w_a + spacing) as isize;
    let mut best_x = high;

    // Busca grossa em passos de 16px
    let mut test_x = high;
    while test_x >= low {
        if occ.collides(&mask_b, test_x, 0, max_h) {
            break;
        }
        best_x = test_x;
        test_x -= 16;
    }

    // Refinamento fino em passos de 2px
    let fine_low = low.max(best_x - 16);
    let mut fx = best_x;
    while fx >= fine_low {
        if occ.collides(&mask_b, fx, 0, max_h) {
            break;
        }
        best_x = fx;
        fx -= 2;
    }

    let bx = best_x.max(0) as usize;
    if occ.collides(&mask_b, bx as isize, 0, max_h) {
        return None;
    }
    let pair_w = bx + w_b;
    if pair_w == 0 || pair_w > usable_width {
        return None;
    }

    let mut pair_canvas = RgbaImage::from_pixel(pair_w as u32, max_h as u32, Rgba([0, 0, 0, 0]));
    composite_rgba_onto(&mut pair_canvas, &a_trim, 0, 0);
    composite_rgba_onto(&mut pair_canvas, &b_rot, bx, 0);
    let pair_cropped = trim_empty_borders(&pair_canvas);

    let area_sep = (w_a * h_a) + (w_b * h_b);
    let area_pair = (pair_cropped.width() as usize) * (pair_cropped.height() as usize);

    if (area_pair as f64) < (area_sep as f64) * 0.95 {
        Some(pair_cropped)
    } else {
        None
    }
}

pub fn pack_strategy(
    images: &[(usize, RgbaImage)],
    max_width: usize,
    spacing: usize,
    margin: usize,
    step: usize,
    allow_rotate: bool,
    performance_mode: &str,
    use_pairs: bool,
    cancel: &AtomicBool,
) -> PackResult {
    let usable_width = max_width.saturating_sub(2 * margin).max(1);
    let scale = 8usize;

    // Pareamento entrelaçado (equivalente ao _create_interlocking_pair do Python)
    let mut target_members = Vec::new();
    let target_pairs: Vec<(usize, RgbaImage)> =
        if use_pairs && allow_rotate && performance_mode != "fast" && images.len() >= 2 {
            let mut used = vec![false; images.len()];
            let mut paired = Vec::with_capacity(images.len());
            for i in 0..images.len() {
                if used[i] || cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let mut matched = false;
                for j in (i + 1)..images.len() {
                    if used[j] {
                        continue;
                    }
                    if let Some(pair_img) =
                        create_interlocking_pair(&images[i].1, &images[j].1, spacing, usable_width)
                    {
                        target_members.push(vec![images[i].0, images[j].0]);
                        paired.push((images[i].0, pair_img));
                        used[i] = true;
                        used[j] = true;
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    target_members.push(vec![images[i].0]);
                    paired.push(images[i].clone());
                    used[i] = true;
                }
            }
            paired
        } else {
            target_members.extend(images.iter().map(|(id, _)| vec![*id]));
            images.to_vec()
        };

    let prepared_base: Vec<Vec<MaskVariant>> = target_pairs
        .par_iter()
        .enumerate()
        .map(|(t_idx, (orig_id, img))| {
            prepare_mask_variants(
                t_idx,
                *orig_id,
                img,
                usable_width,
                spacing,
                allow_rotate,
                if target_members[t_idx].len() > 1 { "balanced" } else { performance_mode },
                scale,
            )
        })
        .filter(|v| !v.is_empty())
        .collect();

    let target_images: Vec<RgbaImage> = target_pairs.into_iter().map(|(_, im)| im).collect();

    if prepared_base.is_empty() {
        return PackResult {
            placements: Vec::new(),
            target_members,
            target_images,
            final_w: max_width,
            final_h: margin * 2,
            useful_area_px: 0,
        };
    }

    let n = prepared_base.len();
    let mut seed1: Vec<usize> = (0..n).collect();
    seed1.sort_by(|&a, &b| {
        let va = &prepared_base[a][0];
        let vb = &prepared_base[b][0];
        (vb.area, vb.h, vb.w).cmp(&(va.area, va.h, va.w))
    });

    if performance_mode == "fast" || n <= 2 {
        let ordered: Vec<&Vec<MaskVariant>> = seed1.iter().map(|&i| &prepared_base[i]).collect();
        let mut res = run_single_pass(
            &ordered,
            max_width,
            spacing,
            margin,
            step,
            performance_mode,
            cancel,
        );
        res.target_members = target_members;
        res.target_images = target_images;
        return res;
    }

    let mut seed2: Vec<usize> = (0..n).collect();
    seed2.sort_by(|&a, &b| {
        let ha = prepared_base[a].iter().map(|v| v.h).max().unwrap_or(0);
        let hb = prepared_base[b].iter().map(|v| v.h).max().unwrap_or(0);
        (hb, prepared_base[b][0].area).cmp(&(ha, prepared_base[a][0].area))
    });

    let mut seed3: Vec<usize> = (0..n).collect();
    seed3.sort_by(|&a, &b| {
        let ba = prepared_base[a][0].w * prepared_base[a][0].h;
        let bb = prepared_base[b][0].w * prepared_base[b][0].h;
        (bb, prepared_base[b][0].area).cmp(&(ba, prepared_base[a][0].area))
    });

    let pop_size = if performance_mode == "quality" { 6 } else { 4 };
    let num_gens = if performance_mode == "quality" { 2 } else { 1 };
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);

    let seeds = [&seed1, &seed2, &seed3];
    let mut population = vec![seed1.clone(), seed2.clone(), seed3.clone()];
    while population.len() < pop_size {
        let base = *seeds.choose(&mut rng).unwrap();
        population.push(mutate_order(base, &mut rng));
    }

    let mut best_result: Option<PackResult> = None;

    for _ in 0..num_gens {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let results: Vec<PackResult> = population
            .par_iter()
            .map(|order| {
                let ordered: Vec<&Vec<MaskVariant>> =
                    order.iter().map(|&i| &prepared_base[i]).collect();
                run_single_pass(
                    &ordered,
                    max_width,
                    spacing,
                    margin,
                    step,
                    performance_mode,
                    cancel,
                )
            })
            .collect();

        let mut ranked: Vec<(usize, usize)> = results
            .iter()
            .enumerate()
            .map(|(i, r)| (i, r.final_h))
            .collect();
        ranked.sort_by_key(|&(_, h)| h);

        let best_idx = ranked[0].0;
        let best_h = ranked[0].1;
        if best_result.as_ref().map(|b| best_h < b.final_h).unwrap_or(true) {
            // Toma o melhor resultado desta geração
            let mut results_opt: Vec<Option<PackResult>> = results.into_iter().map(Some).collect();
            best_result = results_opt[best_idx].take();
        }

        let elite_count = (population.len() / 2).max(2);
        let elites: Vec<Vec<usize>> = ranked
            .iter()
            .take(elite_count)
            .map(|&(i, _)| population[i].clone())
            .collect();

        let mut next_pop = elites.clone();
        while next_pop.len() < pop_size {
            let p1 = elites.choose(&mut rng).unwrap();
            let p2 = elites.choose(&mut rng).unwrap();
            let mut child = crossover_order(p1, p2, &mut rng);
            if rng.gen::<f64>() < 0.4 {
                child = mutate_order(&child, &mut rng);
            }
            next_pop.push(child);
        }
        population = next_pop;
    }

    let mut final_res = best_result.unwrap_or(PackResult {
        target_members: Vec::new(),
        placements: Vec::new(),
        target_images: Vec::new(),
        final_w: max_width,
        final_h: margin * 2,
        useful_area_px: 0,
    });
    final_res.target_members = target_members;
    final_res.target_images = target_images;
    final_res
}

/// Check the same raster the JPEG compositor will draw. The pair builder checks
/// internal clearance before merging; quarter turns preserve that clearance.
pub fn validate_layout(
    result: &PackResult,
    requested: &[(usize, &str)],
    margin: usize,
    spacing: usize,
) -> Result<usize, String> {
    let mut occupied = BitGrid::new(result.final_w, result.final_h);
    let mut seen = HashSet::new();
    let mut errors = Vec::new();
    let names: std::collections::HashMap<_, _> = requested.iter().copied().collect();
    for placement in &result.placements {
        let ids = &result.target_members[placement.target_idx];
        let label = ids
            .iter()
            .map(|id| names.get(id).copied().unwrap_or("?"))
            .collect::<Vec<_>>()
            .join(" + ");
        for id in ids {
            if !names.contains_key(id) || !seen.insert(*id) {
                errors.push(format!("{label}: identificação duplicada ou desconhecida"));
            }
        }
        let image = placed_image(&result.target_images[placement.target_idx], placement.angle);
        let (mask, area) = BitGrid::from_alpha(&image);
        if area == 0
            || placement.x < margin
            || placement.y < margin
            || placement.x + mask.w > result.final_w.saturating_sub(margin)
            || placement.y + mask.h > result.final_h.saturating_sub(margin)
        {
            errors.push(format!("{label}: arte vazia ou fora da margem"));
            continue;
        }
        if occupied.collides(
            &mask,
            placement.x as isize,
            placement.y as isize,
            result.final_h,
        ) {
            errors.push(format!("{label}: sobreposição ou espaçamento insuficiente"));
        }
        occupied.stamp_or(
            &mask.dilate_circular(spacing),
            placement.x as isize - spacing as isize,
            placement.y as isize - spacing as isize,
        );
    }
    for (id, name) in requested {
        if !seen.contains(id) {
            errors.push(format!("{name}: sem encaixe na largura útil com as rotações permitidas ou sem pixels visíveis"));
        }
    }
    if errors.is_empty() {
        Ok(seen.len())
    } else {
        Err(errors.join("\n"))
    }
}

fn placed_image(base: &RgbaImage, angle: i32) -> RgbaImage {
    let trimmed = trim_empty_borders(base);
    if angle == 0 {
        trimmed
    } else {
        trim_empty_borders(&rotate_image_angle(&trimmed, angle))
    }
}

/// Composição final do canvas RGBA com alpha-blending inteiro sobre fundo branco.
/// Rotaciona apenas o ângulo vencedor sob demanda (economiza ~95% de RAM!).
pub fn build_canvas(
    placements: &[PackedPlacement],
    target_images: &[RgbaImage],
    width: usize,
    height: usize,
) -> RgbaImage {
    let mut canvas = vec![255u8; width * height * 4];

    for p in placements {
        let Some(base_img) = target_images.get(p.target_idx) else {
            continue;
        };
        let img_ref = placed_image(base_img, p.angle);
        let src = img_ref.as_raw();
        let sw = img_ref.width() as usize;
        let sh = img_ref.height() as usize;
        let h_fit = sh.min(height.saturating_sub(p.y));
        let w_fit = sw.min(width.saturating_sub(p.x));

        for r in 0..h_fit {
            let dst_row = (p.y + r) * width * 4 + p.x * 4;
            let src_row = r * sw * 4;
            for c in 0..w_fit {
                let sb = src_row + c * 4;
                let a = src[sb + 3] as u16;
                if a == 0 {
                    continue;
                }
                let db = dst_row + c * 4;
                if a == 255 {
                    canvas[db] = src[sb];
                    canvas[db + 1] = src[sb + 1];
                    canvas[db + 2] = src[sb + 2];
                    canvas[db + 3] = 255;
                } else {
                    let ia = 255 - a;
                    canvas[db] = ((src[sb] as u16 * a + canvas[db] as u16 * ia + 127) >> 8) as u8;
                    canvas[db + 1] =
                        ((src[sb + 1] as u16 * a + canvas[db + 1] as u16 * ia + 127) >> 8) as u8;
                    canvas[db + 2] =
                        ((src[sb + 2] as u16 * a + canvas[db + 2] as u16 * ia + 127) >> 8) as u8;
                    canvas[db + 3] = canvas[db + 3].max(src[sb + 3]);
                }
            }
        }
    }

    RgbaImage::from_raw(width as u32, height as u32, canvas).unwrap()
}
