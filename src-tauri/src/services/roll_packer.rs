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
use crate::algorithms::packing::{build_canvas, pack_strategy, validate_layout};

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
    pub requested_count: usize,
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

    let empty: Vec<_> = image_items.iter()
        .filter(|item| item.image.pixels().all(|pixel| pixel[3] == 0))
        .map(|item| item.name.as_str())
        .collect();
    if !empty.is_empty() {
        return Err(anyhow!("Artes sem pixels visíveis antes da aplicação dos rótulos: {}", empty.join(", ")));
    }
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

    let requested: Vec<_> = image_items
        .iter()
        .map(|it| (it.id, it.name.as_str()))
        .collect();
    let mut evaluate = |use_pairs| -> Result<_> {
        let start = Instant::now();
        let result = pack_strategy(
            &labeled_images,
            roll_px,
            spacing_px,
            margin_px,
            effective_step,
            req.allow_rotate,
            &req.performance_mode,
            use_pairs,
            cancel,
        );
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("Operação cancelada pelo usuário."));
        }
        let count = validate_layout(&result, &requested, margin_px, spacing_px)
            .map_err(|message| anyhow!("Falha na conferência do rolo:\n{message}"))?;
        let pairs = result
            .target_members
            .iter()
            .filter(|ids| ids.len() == 2)
            .count();
        log_fn(
            &format!(
                "  Conferência: {count} artes, {pairs} pares, {:.1} cm em {:.2}s.\n",
                result.final_h as f64 * 2.54 / 100.0,
                start.elapsed().as_secs_f64()
            ),
            "info",
        );
        Ok((result, count))
    };
    let paired = evaluate(true);
    let compare = req.performance_mode == "quality"
        && req.allow_rotate
        && requested.len() >= 2
        && paired.as_ref().map_or(true, |(r, _)| {
            r.target_members.iter().any(|ids| ids.len() == 2)
        });
    let (pack_res, packed_count) = if compare && !cancel.load(Ordering::Relaxed) {
        match (paired, evaluate(false)) {
            (Ok(pair), Ok(single)) if pair.0.final_h < single.0.final_h => pair,
            (_, Ok(single)) => single,
            (Ok(pair), Err(_)) => pair,
            (_, Err(error)) => return Err(error),
        }
    } else {
        paired?
    };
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

    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Operação cancelada pelo usuário."));
    }
    let staging = tempfile::tempdir_in(&folder_path)?;
    let mut pending = Vec::new();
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
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("Operação cancelada pelo usuário."));
            }
            let staged = staging.path().join(format!("{i}.jpg"));
            save_jpeg_with_dpi(&part, &staged, 100, jpeg_quality)?;
            pending.push((staged, part_path.clone()));
            output_paths.push(part_path.to_string_lossy().to_string());
        }
        output_path = PathBuf::from(&output_paths[0]);
    } else {
        let staged = staging.path().join("roll.jpg");
        save_jpeg_with_dpi(&final_rgb, &staged, 100, jpeg_quality)?;
        pending.push((staged, output_path.clone()));
        output_paths.push(output_path.to_string_lossy().to_string());

    }
    drop(final_rgb);
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Operação cancelada pelo usuário."));
    }
    commit_outputs(staging, &pending)?;

    let elapsed = (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0;
    log_fn(&format!("  ✓ {} artes encaixadas em {:.2}s!\n", packed_count, elapsed), "ok");

    Ok(RollPackExecution {
        summary: RollPackSummary {
            output_path: output_path.to_string_lossy().to_string(),
            output_paths,
            packed_count,
            requested_count: requested.len(),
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

/// Keep existing parts recoverable if a later destination (e.g. on a share) is locked.
fn commit_outputs(staging: tempfile::TempDir, pending: &[(PathBuf, PathBuf)]) -> Result<()> {
    let mut backups = Vec::new();
    let mut installed = Vec::new();
    let commit = (|| -> Result<()> {
        for (i, (_, destination)) in pending.iter().enumerate() {
            if destination.try_exists()? {
                anyhow::ensure!(
                    destination.is_file(),
                    "Destino inválido: {}",
                    destination.display()
                );
                let backup = staging.path().join(format!("previous-{i}"));
                std::fs::rename(destination, &backup)?;
                backups.push((destination, backup));
            }
        }
        for (staged, destination) in pending {
            std::fs::rename(staged, destination)?;
            installed.push(destination);
        }
        Ok(())
    })();
    if let Err(error) = commit {
        let mut recovered = true;
        for destination in installed {
            recovered &= std::fs::remove_file(destination).is_ok();
        }
        for (destination, backup) in backups {
            recovered &= std::fs::rename(backup, destination).is_ok();
        }
        if !recovered {
            return Err(anyhow!(
                "Falha ao restaurar a saída após {error}. Arquivos de recuperação: {}",
                staging.keep().display()
            ));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn rectangle(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([18, 42, 84, 255]))
    }

    #[test]
    fn verifies_rotation_margins_and_clearance() {
        let images = [(2, rectangle(50, 12)), (5, rectangle(50, 12))];
        let names = [(2, "a.png"), (5, "b.png")];
        let mut result = pack_strategy(
            &images,
            16,
            3,
            2,
            2,
            true,
            "fast",
            false,
            &AtomicBool::new(false),
        );
        assert_eq!(validate_layout(&result, &names, 2, 3), Ok(2));
        assert!(result.placements.iter().all(|p| p.w == 12 && p.x == 2));
        result.placements[1].y = result.placements[0].y + 52;
        assert!(validate_layout(&result, &names, 2, 3)
            .unwrap_err()
            .contains("espaçamento"));
        result.placements[1].x = 1;
        assert!(validate_layout(&result, &names, 2, 3)
            .unwrap_err()
            .contains("margem"));
    }

    fn item(id: usize, image: RgbaImage) -> LoadedImageItem {
        LoadedImageItem {
            id,
            path: PathBuf::new(),
            name: format!("arte-{id}.png"),
            image,
            width_cm: 0.0,
            height_cm: 0.0,
            category: String::new(),
            category_confidence: 0.0,
            category_alternatives: Vec::new(),
            quality: String::new(),
            quality_confidence: 0.0,
        }
    }

    fn request(folder: &std::path::Path) -> RollPackRequest {
        RollPackRequest {
            folder: folder.to_string_lossy().into(),
            largura_cm: 3.0,
            margem_cm: 0.0,
            espaco_cm: 0.0,
            threshold: 245,
            step_px: 2,
            allow_rotate: true,
            output_name: "teste.jpg".into(),
            performance_mode: "quality".into(),
            label_position: "overlay_top_left".into(),
            label_date: String::new(),
            label_text_color: [0; 4],
        }
    }

    #[test]
    fn quality_selects_shortest_complete_roll_and_counts_originals() {
        let shape = RgbaImage::from_fn(48, 32, |x, y| {
            if x < 6 || y < 6 {
                Rgba([30, 10, 20, 255])
            } else {
                Rgba([0; 4])
            }
        });
        let images = vec![
            item(7, shape.clone()),
            item(19, shape),
            item(21, rectangle(32, 25)),
        ];
        let tmp = tempfile::tempdir().unwrap();
        let mut req = request(tmp.path());
        let cancel = AtomicBool::new(false);
        let labeled: Vec<_> = images
            .iter()
            .map(|it| {
                (
                    it.id,
                    add_label_to_image(
                        &it.image,
                        "",
                        &req.label_position,
                        30.0,
                        "",
                        req.label_text_color,
                    ),
                )
            })
            .collect();
        let names = [(7, "a"), (19, "b"), (21, "c")];
        for width_cm in [2.0, 2.5, 3.0] {
            req.largura_cm = width_cm;
            let mut shortest = usize::MAX;
            for pairs in [true, false] {
                let start = Instant::now();
                let result = pack_strategy(
                    &labeled,
                    cm_to_px(width_cm, 100) as usize,
                    0,
                    0,
                    2,
                    true,
                    "quality",
                    pairs,
                    &cancel,
                );
                assert_eq!(result.placements.len(), if pairs { 2 } else { 3 });
                assert_eq!(validate_layout(&result, &names, 0, 0), Ok(3));
                eprintln!(
                    "largura={width_cm} cm, pares={pairs}: 3 artes, {} px, {:?}",
                    result.final_h,
                    start.elapsed()
                );
                shortest = shortest.min(result.final_h);
            }
            let run = execute_roll_packer(&req, &images, &cancel, |_, _| {}, |_| {}).unwrap();
            assert_eq!(run.summary.final_height_px, shortest);
            assert_eq!(
                (run.summary.packed_count, run.summary.requested_count),
                (3, 3)
            );
            assert!(image::open(run.summary.output_path).is_ok());
        }
    }

    #[test]
    fn restores_previous_parts_on_publication_failure() {
        let job = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir_in(job.path()).unwrap();
        let first = job.path().join("part1.jpg");
        let second = job.path().join("part2.jpg");
        let new_first = staging.path().join("part1.jpg");
        let missing = staging.path().join("missing.jpg");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        std::fs::write(&new_first, b"new first").unwrap();
        assert!(commit_outputs(
            staging,
            &[(new_first, first.clone()), (missing, second.clone())]
        )
        .is_err());
        assert_eq!(std::fs::read(first).unwrap(), b"first");
        assert_eq!(std::fs::read(second).unwrap(), b"second");
    }

    #[test]
    fn incomplete_or_cancelled_job_preserves_previous_jpeg() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("teste.jpg");
        std::fs::write(&path, b"previous output").unwrap();
        let mut req = request(tmp.path());
        req.allow_rotate = false;
        let cancel = AtomicBool::new(false);
        let error = execute_roll_packer(
            &req,
            &[item(3, rectangle(160, 12))],
            &cancel,
            |_, _| {},
            |_| {},
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("arte-3.png"));
        assert_eq!(std::fs::read(&path).unwrap(), b"previous output");
        let result = execute_roll_packer(
            &req,
            &[item(3, rectangle(24, 12))],
            &cancel,
            |_, _| {},
            |status| {
                if status.starts_with("Gerando imagem") {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert!(result.err().unwrap().to_string().contains("cancelada"));
        assert_eq!(std::fs::read(path).unwrap(), b"previous output");
    }
}
