use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{anyhow, Result};
use fast_image_resize::FilterType;
use image::{imageops, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::algorithms::image_ops::{
    add_label_to_image, cm_to_px, resize_rgba, rgba_to_white_background, save_jpeg_with_dpi,
    LoadedImageItem,
};
use crate::algorithms::packing::{build_canvas, pack_images_masked};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollPackRequest {
    pub folder: String,
    pub largura_cm: f64,
    pub margem_cm: f64,
    pub espaco_cm: f64,
    pub threshold: u8,
    pub step_px: u32,
    pub allow_rotate: bool,
    pub output_name: String,
    pub performance_mode: String, // "fast" | "balanced" | "quality"
    pub label_position: String,
    #[serde(default)]
    pub label_date: String,
    #[serde(default = "default_black")]
    pub label_text_color: [u8; 4],
}

fn default_black() -> [u8; 4] {
    [0, 0, 0, 255]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollPackSummary {
    pub output_path: String,
    pub output_paths: Vec<String>,
    pub packed_count: usize,
    pub final_width_px: usize,
    pub final_height_px: usize,
    pub final_width_cm: f64,
    pub final_height_cm: f64,
    pub yield_pct: f64,
    pub waste_pct: f64,
    pub useful_area_m2: f64,
    pub total_area_m2: f64,
    pub elapsed_seconds: f64,
    pub preview_version: u64,
}

pub struct RollPackExecution {
    pub summary: RollPackSummary,
    pub preview_rgba: RgbaImage,
}

pub fn execute_roll_packer<FLog, FStatus>(
    req: &RollPackRequest,
    image_items: &[LoadedImageItem],
    cancel: &AtomicBool,
    mut log_fn: FLog,
    mut status_fn: FStatus,
) -> Result<RollPackExecution>
where
    FLog: FnMut(&str, &str),
    FStatus: FnMut(&str),
{
    let t0 = Instant::now();
    if image_items.is_empty() {
        return Err(anyhow!("Nenhuma imagem carregada para montar o rolo."));
    }

    let (profile_label, step_mult, jpeg_quality) = match req.performance_mode.as_str() {
        "quality" => ("Qualidade", 0.75, 95u8),
        "fast" => ("Rápido", 2.0, 88u8),
        _ => ("Balanceado", 1.0, 92u8),
    };

    let roll_px = cm_to_px(req.largura_cm, 100) as usize;
    let spacing_px = cm_to_px(req.espaco_cm, 100) as usize;
    let margin_px = cm_to_px(req.margem_cm, 100) as usize;
    let usable_width = roll_px.saturating_sub(2 * margin_px).max(1);
    let effective_step = ((req.step_px.max(1) as f64) * step_mult).round().max(1.0) as usize;

    log_fn("──────────────────────────────────────────────────────────\n", "muted");
    log_fn(&format!("  Rolo: {:.1}cm = {}px  |  Área útil: {}px\n", req.largura_cm, roll_px, usable_width), "info");
    log_fn(&format!("  Margem: {:.1}cm ({}px)  |  Espaçamento: {:.1}cm ({}px)\n", req.margem_cm, margin_px, req.espaco_cm, spacing_px), "info");
    log_fn(&format!("  Perfil: {}  |  Step: {}px  |  Rotação: {}\n", profile_label, effective_step, if req.allow_rotate { "SIM" } else { "NÃO" }), "info");
    log_fn("──────────────────────────────────────────────────────────\n\n", "muted");

    status_fn("Aplicando rótulos...");
    let labeled_images: Vec<(usize, RgbaImage)> = image_items
        .par_iter()
        .map(|it| {
            let labeled = add_label_to_image(
                &it.image,
                &it.category,
                &req.label_position,
                30.0,
                &req.label_date,
                req.label_text_color,
            );
            (it.id, labeled)
        })
        .collect();

    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Operação cancelada pelo usuário."));
    }

    status_fn("Calculando layout poligonal (Rust Bitset)...");
    log_fn("Calculando layout poligonal por máscara alfa (BitGrid 64-bit)...\n", "info");

    let pack_res = pack_images_masked(
        &labeled_images,
        roll_px,
        spacing_px,
        margin_px,
        effective_step,
        req.allow_rotate,
        &req.performance_mode,
        cancel,
    );
    drop(labeled_images);

    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Operação cancelada pelo usuário."));
    }

    let final_w = pack_res.final_w;
    let final_h = pack_res.final_h;
    let total_canvas_px = (final_w * final_h).max(1) as f64;
    let yield_pct = ((pack_res.useful_area_px as f64 / total_canvas_px) * 1000.0).round() / 10.0;
    let waste_pct = ((100.0 - yield_pct).max(0.0) * 10.0).round() / 10.0;

    let useful_area_m2 = ((pack_res.useful_area_px as f64 * (0.0254 * 0.0254) / 10000.0) * 1000.0).round() / 1000.0;
    let total_area_m2 = (((final_w as f64 * 0.0254) * (final_h as f64 * 0.0254) / 10000.0) * 1000.0).round() / 1000.0;
    let final_w_cm = (final_w as f64 / 100.0) * 2.54;
    let final_h_cm = (final_h as f64 / 100.0) * 2.54;

    log_fn(&format!("  Canvas final: {}×{}px ({:.1}cm × {:.1}cm)\n", final_w, final_h, final_w_cm, final_h_cm), "info");
    log_fn(&format!("  Aproveitamento Útil: {:.1}%  |  Desperdício: {:.1}%\n", yield_pct, waste_pct), "ok");
    log_fn(&format!("  Área Total: {:.3} m²  (Útil: {:.3} m²)\n\n", total_area_m2, useful_area_m2), "muted");

    status_fn("Gerando imagem final do rolo...");
    let final_rgba = build_canvas(&pack_res.placements, &pack_res.target_images, final_w, final_h);
    let packed_count = pack_res.placements.len();
    drop(pack_res);

    // Gera preview redimensionado em RAM (máx 1800px de largura para visualização instantânea)
    let preview_rgba = if final_w > 1800 {
        let scale = 1800.0 / final_w as f64;
        let ph = ((final_h as f64) * scale).round().max(1.0) as u32;
        resize_rgba(&final_rgba, 1800, ph, FilterType::Bilinear)
    } else {
        final_rgba.clone()
    };

    let final_rgb = rgba_to_white_background(&final_rgba);
    drop(final_rgba);

    let folder_path = PathBuf::from(&req.folder);
    let mut output_name = req.output_name.trim().to_string();
    if output_name.is_empty() {
        output_name = "rolo_final.jpg".to_string();
    }
    if !output_name.to_lowercase().ends_with(".jpg") && !output_name.to_lowercase().ends_with(".jpeg") {
        output_name.push_str(".jpg");
    }

    let mut output_path = folder_path.join(&output_name);
    let mut output_paths: Vec<String> = Vec::new();
    const MAX_JPEG_DIM: usize = 65000;

    if final_h > MAX_JPEG_DIM {
        log_fn(&format!("  ⚠ Imagem longa ({}px > 65000px). Dividindo em partes JPEG...\n", final_h), "warn");
        let num_parts = (final_h + MAX_JPEG_DIM - 1) / MAX_JPEG_DIM;
        let stem = output_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("rolo_final")
            .to_string();

        for i in 0..num_parts {
            let y0 = (i * MAX_JPEG_DIM) as u32;
            let h_part = ((final_h - i * MAX_JPEG_DIM).min(MAX_JPEG_DIM)) as u32;
            let part = imageops::crop_imm(&final_rgb, 0, y0, final_w as u32, h_part).to_image();
            let part_path = folder_path.join(format!("{}_parte{}.jpg", stem, i + 1));
            save_jpeg_with_dpi(&part, &part_path, 100, jpeg_quality)?;
            log_fn(&format!("    ✓ Parte {} salva: {}\n", i + 1, part_path.file_name().unwrap().to_string_lossy()), "ok");
            output_paths.push(part_path.to_string_lossy().to_string());
        }
        output_path = PathBuf::from(&output_paths[0]);
    } else {
        save_jpeg_with_dpi(&final_rgb, &output_path, 100, jpeg_quality)?;
        output_paths.push(output_path.to_string_lossy().to_string());
        log_fn(&format!("  ✓ Salvo em: {}\n", output_path.display()), "ok");
    }
    drop(final_rgb);

    let elapsed = (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0;
    log_fn(&format!("  ✓ {} artes encaixadas em {:.2}s!\n", packed_count, elapsed), "ok");

    Ok(RollPackExecution {
        summary: RollPackSummary {
            output_path: output_path.to_string_lossy().to_string(),
            output_paths,
            packed_count,
            final_width_px: final_w,
            final_height_px: final_h,
            final_width_cm: (final_w_cm * 10.0).round() / 10.0,
            final_height_cm: (final_h_cm * 10.0).round() / 10.0,
            yield_pct,
            waste_pct,
            useful_area_m2,
            total_area_m2,
            elapsed_seconds: elapsed,
            preview_version: 0,
        },
        preview_rgba,
    })
}
