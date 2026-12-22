pub mod algorithms;
pub mod services;
pub mod state;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use rayon::prelude::*;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

fn preview_base_url() -> &'static str {
    if cfg!(windows) {
        "http://preview.localhost"
    } else {
        "preview://localhost"
    }
}

use crate::algorithms::classifier::{
    get_prod_classifier, get_quality_classifier, ImageClassifier,
};
use crate::algorithms::image_ops::{
    cm_to_px, prepare_art, process_images_folder,
};
use crate::services::roll_packer::{execute_roll_packer, RollPackRequest, RollPackSummary};
use crate::state::AppState;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogEvent {
    text: String,
    level: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageItemDto {
    pub id: usize,
    pub name: String,
    pub path: String,
    pub width_px: u32,
    pub height_px: u32,
    pub width_cm: f64,
    pub height_cm: f64,
    pub category: String,
    pub category_confidence: f64,
    pub category_alternatives: Vec<(String, f64)>,
    pub quality: String,
    pub quality_confidence: f64,
    pub thumb_url: String,
}

fn emit_log(app: &AppHandle, text: &str, level: &str) {
    let _ = app.emit(
        "roll-log",
        LogEvent {
            text: text.to_string(),
            level: level.to_string(),
        },
    );
}

fn emit_status(app: &AppHandle, status: &str) {
    let _ = app.emit("roll-status", status.to_string());
}

struct ActiveWorkersGuard {
    counter: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl ActiveWorkersGuard {
    fn new(counter: std::sync::Arc<std::sync::atomic::AtomicUsize>, count: usize) -> Self {
        counter.store(count, Ordering::Relaxed);
        Self { counter }
    }
}

impl Drop for ActiveWorkersGuard {
    fn drop(&mut self) {
        self.counter.store(0, Ordering::Relaxed);
    }
}

#[tauri::command]
async fn load_images_from_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    folder: String,
    largura_cm: f64,
    margem_cm: f64,
    threshold: u8,
) -> Result<Vec<ImageItemDto>, String> {
    state.cancel_flag.store(false, Ordering::Relaxed);
    let cancel = state.cancel_flag.clone();
    let workers_counter = state.active_threads.clone();
    let app_bg = app.clone();
    let folder_path = PathBuf::from(&folder);

    let roll_px = cm_to_px(largura_cm, 100);
    let margin_px = cm_to_px(margem_cm, 100);
    let usable_w = roll_px.saturating_sub(2 * margin_px).max(1);

    emit_status(&app, "Carregando e classificando imagens...");

    let loaded = tokio::task::spawn_blocking(move || {
        let _guard = ActiveWorkersGuard::new(workers_counter, rayon::current_num_threads());
        process_images_folder(&folder_path, usable_w, threshold, &cancel, |msg, lvl| {
            emit_log(&app_bg, msg, lvl);
        })
    })
    .await
    .map_err(|e| e.to_string())?;

    // Gerar miniaturas PNG em paralelo (Rayon + PNG Fast) para o protocolo preview
    let ver = state.next_preview_version();
    let base_url = preview_base_url();
    let thumb_pairs: Vec<(usize, Option<Vec<u8>>)> = loaded
        .par_iter()
        .map(|it| (it.id, AppState::encode_png_bytes(&it.image, 260)))
        .collect();

    let mut thumbs = std::collections::HashMap::with_capacity(loaded.len());
    for (id, png_opt) in thumb_pairs {
        if let Some(png) = png_opt {
            thumbs.insert(id, png);
        }
    }

    let dtos: Vec<ImageItemDto> = loaded
        .iter()
        .map(|it| ImageItemDto {
            id: it.id,
            name: it.name.clone(),
            path: it.path.to_string_lossy().to_string(),
            width_px: it.image.width(),
            height_px: it.image.height(),
            width_cm: (it.width_cm * 10.0).round() / 10.0,
            height_cm: (it.height_cm * 10.0).round() / 10.0,
            category: it.category.clone(),
            category_confidence: it.category_confidence,
            category_alternatives: it.category_alternatives.clone(),
            quality: it.quality.clone(),
            quality_confidence: it.quality_confidence,
            thumb_url: format!("{}/item/{}?v={}", base_url, it.id, ver),
        })
        .collect();

    *state.items.write().unwrap() = loaded;
    *state.thumbnails.write().unwrap() = thumbs;

    emit_status(&app, "Imagens carregadas");
    Ok(dtos)
}

#[tauri::command]
async fn list_categories() -> Vec<String> {
    tokio::task::spawn_blocking(|| {
        let mut cls = get_prod_classifier().write().unwrap();
        cls.list_categories()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn update_item_category(
    state: State<'_, AppState>,
    item_id: usize,
    category: String,
    learn: bool,
) -> Result<bool, String> {
    let label = category.clone();
    let (image, path, name) = {
        let items = state.items.read().unwrap();
        let item = items
            .iter()
            .find(|i| i.id == item_id)
            .ok_or("Item não encontrado")?;
        (
            learn.then(|| item.image.clone()),
            item.path.clone(),
            item.name.clone(),
        )
    };
    if let Some(image) = image {
        tokio::task::spawn_blocking(move || {
            get_prod_classifier()
                .write()
                .unwrap()
                .learn_sample(&image, &label, &name)
        })
        .await
        .map_err(|e| e.to_string())??;
    }
    let mut items = state.items.write().unwrap();
    let item = items
        .iter_mut()
        .find(|i| i.id == item_id && i.path == path)
        .ok_or("A pasta de artes mudou durante a correção")?;
    item.category = category;
    item.category_confidence = 100.0;
    Ok(true)
}

#[tauri::command]
async fn update_item_quality(
    state: State<'_, AppState>,
    item_id: usize,
    quality: String,
    learn: bool,
) -> Result<bool, String> {
    let label = quality.clone();
    let (image, path, name) = {
        let items = state.items.read().unwrap();
        let item = items
            .iter()
            .find(|i| i.id == item_id)
            .ok_or("Item não encontrado")?;
        (
            learn.then(|| item.image.clone()),
            item.path.clone(),
            item.name.clone(),
        )
    };
    if let Some(image) = image {
        tokio::task::spawn_blocking(move || {
            get_quality_classifier()
                .write()
                .unwrap()
                .learn_sample(&image, &label, &name)
        })
        .await
        .map_err(|e| e.to_string())??;
    }
    let mut items = state.items.write().unwrap();
    let item = items
        .iter_mut()
        .find(|i| i.id == item_id && i.path == path)
        .ok_or("A pasta de artes mudou durante a correção")?;
    item.quality = quality;
    item.quality_confidence = 100.0;
    Ok(true)
}

#[tauri::command]
async fn clear_folder_cache(folder: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let mut removed = false;
        let folder_cache = PathBuf::from(folder).join(".ajudante_cache");
        if folder_cache.exists() {
            let _ = fs::remove_dir_all(&folder_cache);
            removed = true;
        }
        let ssd_cache = crate::algorithms::classifier::get_app_config_dir().join("img_cache");
        if ssd_cache.exists() {
            let _ = fs::remove_dir_all(&ssd_cache);
            removed = true;
        }
        if removed {
            Ok("Cache local de imagens removido com sucesso.".into())
        } else {
            Ok("Nenhum cache encontrado.".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_roll_packer_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RollPackRequest,
) -> Result<RollPackSummary, String> {
    state.cancel_flag.store(false, Ordering::Relaxed);
    let cancel = state.cancel_flag.clone();
    let items_snapshot = state.items.read().unwrap().clone();
    if items_snapshot.is_empty() {
        return Err("Carregue as imagens antes de gerar o rolo.".into());
    }

    let app_log = app.clone();
    let app_status = app.clone();
    let workers_counter = state.active_threads.clone();

    let exec = tokio::task::spawn_blocking(move || {
        let _guard = ActiveWorkersGuard::new(workers_counter, rayon::current_num_threads());
        execute_roll_packer(
            &request,
            &items_snapshot,
            &cancel,
            |msg, lvl| emit_log(&app_log, msg, lvl),
            |st| emit_status(&app_status, st),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let ver = state.next_preview_version();
    if let Some(png) = AppState::encode_png_bytes(&exec.preview_rgba, 2200) {
        *state.roll_preview_png.write().unwrap() = Some(png);
    }

    let mut summary = exec.summary;
    summary.preview_version = ver;
    emit_status(&app, "Concluído");
    Ok(summary)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMetricsDto {
    pub cpu_pct: f32,
    pub app_ram_mb: u64,
    pub sys_ram_used_gb: f64,
    pub sys_ram_total_gb: f64,
    pub active_threads: usize,
    pub total_threads: usize,
    pub loaded_images: usize,
}

#[tauri::command]
async fn get_system_metrics(state: State<'_, AppState>) -> Result<SystemMetricsDto, String> {
    let mut sys = state.sys.lock().map_err(|e| e.to_string())?;
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[state.pid]), true);

    let cpu_pct = (sys.global_cpu_usage() * 10.0).round() / 10.0;
    let app_ram_mb = sys
        .process(state.pid)
        .map(|p| p.memory() / (1024 * 1024))
        .unwrap_or(0);
    let sys_ram_used_gb =
        ((sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0)) * 10.0).round() / 10.0;
    let sys_ram_total_gb =
        ((sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0)) * 10.0).round() / 10.0;
    let total_threads = rayon::current_num_threads();
    let active_threads = state.active_threads.load(Ordering::Relaxed);
    let loaded_images = state.items.read().map(|v| v.len()).unwrap_or(0);

    Ok(SystemMetricsDto {
        cpu_pct,
        app_ram_mb,
        sys_ram_used_gb,
        sys_ram_total_gb,
        active_threads,
        total_threads,
        loaded_images,
    })
}

#[tauri::command]
fn cancel_current_task(state: State<'_, AppState>) {
    state.cancel_flag.store(true, Ordering::Relaxed);
}

// ── Central de Inteligência & Categorias (Gestão + Test Lab) ─────────────────

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryInfoDto {
    pub name: String,
    pub sample_count: usize,
    pub folder_path: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifierOverviewDto {
    pub training_dir: String,
    pub cache_exists: bool,
    pub cache_size_kb: u64,
    pub total_categories: usize,
    pub total_samples: usize,
    pub categories: Vec<CategoryInfoDto>,
    pub rules: std::collections::HashMap<String, Vec<String>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestLabDiagnosticDto {
    pub filename: String,
    pub preview_url: String,
    pub category: String,
    pub category_confidence: f64,
    pub alternatives: Vec<(String, f64)>,
    pub rule_matched: Option<String>,
    pub quality: String,
    pub quality_confidence: f64,
    pub aspect_ratio: f64,
    pub width_cm: f64,
    pub height_cm: f64,
    pub fill_ratio_pct: f64,
    pub contour_complexity: f64,
    pub edge_density_pct: f64,
    pub sharpness_tenengrad: f64,
    pub sharpness_laplacian_norm: f64,
}

#[tauri::command]
async fn get_classifier_overview() -> Result<ClassifierOverviewDto, String> {
    tokio::task::spawn_blocking(|| {
        let mut cls = get_prod_classifier().write().unwrap();
        let all_cats = cls.list_categories();
        let mut categories = Vec::with_capacity(all_cats.len());
        let mut total_samples = 0usize;

        for cat in &all_cats {
            let count = cls.features.get(cat).map(|v| v.len()).unwrap_or(0);
            total_samples += count;
            categories.push(CategoryInfoDto {
                name: cat.clone(),
                sample_count: count,
                folder_path: cls.training_dir.join(cat).to_string_lossy().to_string(),
            });
        }

        let (cache_exists, cache_size_kb) = if cls.cache_file.exists() {
            let sz = fs::metadata(&cls.cache_file).map(|m| m.len() / 1024).unwrap_or(0);
            (true, sz)
        } else {
            (false, 0)
        };

        Ok(ClassifierOverviewDto {
            training_dir: cls.training_dir.to_string_lossy().to_string(),
            cache_exists,
            cache_size_kb,
            total_categories: categories.len(),
            total_samples,
            categories,
            rules: cls.rules_engine.rules.clone(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn add_classifier_category(name: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let mut cls = get_prod_classifier().write().unwrap();
        cls.add_category(&name)?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rename_classifier_category(old_name: String, new_name: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let mut cls = get_prod_classifier().write().unwrap();
        cls.rename_category(&old_name, &new_name)?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn delete_classifier_category(name: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let mut cls = get_prod_classifier().write().unwrap();
        cls.delete_category(&name)?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn save_keyword_rule(category: String, keywords: Vec<String>) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let mut cls = get_prod_classifier().write().unwrap();
        cls.save_rule(&category, keywords)?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn change_training_dir(new_dir: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let mut cls = get_prod_classifier().write().unwrap();
        Ok(cls.set_training_dir(PathBuf::from(new_dir)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn force_retrain_classifier() -> Result<String, String> {
    tokio::task::spawn_blocking(|| {
        let ok_prod = get_prod_classifier().write().unwrap().train(true);
        let ok_qual = get_quality_classifier().write().unwrap().train(true);
        Ok(format!(
            "Retreino concluído (Produção: {}, Qualidade: {}).",
            if ok_prod { "OK" } else { "pasta indisponível" },
            if ok_qual { "OK" } else { "pasta indisponível" }
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn clear_classifier_cache() -> Result<String, String> {
    tokio::task::spawn_blocking(|| {
        get_prod_classifier().write().unwrap().clear_cache_file();
        get_quality_classifier().write().unwrap().clear_cache_file();
        Ok("Caches locais de produção e qualidade limpos.".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn diagnose_test_image(
    state: State<'_, AppState>,
    image_path: String,
) -> Result<TestLabDiagnosticDto, String> {
    let path = PathBuf::from(&image_path);
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imagem")
        .to_string();

    let (clean_img, feat, prod_res, qual_res) = tokio::task::spawn_blocking(move || {
        let clean = prepare_art(&path, 245).map_err(|e| e.to_string())?;
        let feat = ImageClassifier::extract_features(&clean)
            .ok_or_else(|| "Falha ao extrair features da imagem.".to_string())?;
        let prod_res = {
            let mut cls = get_prod_classifier().write().unwrap();
            if !cls.trained {
                cls.train(false);
            }
            cls.classify_with_details(&clean, Some(&filename))
        };
        let qual_res = {
            let mut cls = get_quality_classifier().write().unwrap();
            if !cls.trained {
                cls.train(false);
            }
            cls.classify_with_details(&clean, Some(&filename))
        };
        Ok::<_, String>((clean, feat, prod_res, qual_res))
    })
    .await
    .map_err(|e| e.to_string())??;

    let ver = state.next_preview_version();
    if let Some(png) = AppState::encode_png_bytes(&clean_img, 480) {
        *state.test_lab_preview_png.write().unwrap() = Some(png);
    }
    let fname_ret = PathBuf::from(&image_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imagem")
        .to_string();
    *state.test_lab_image.write().unwrap() = Some((fname_ret.clone(), clean_img));

    Ok(TestLabDiagnosticDto {
        filename: fname_ret,
        preview_url: format!("{}/test-lab?v={}", preview_base_url(), ver),
        category: prod_res.category,
        category_confidence: prod_res.confidence_pct,
        alternatives: prod_res.alternatives,
        rule_matched: prod_res.rule_matched,
        quality: qual_res.category,
        quality_confidence: qual_res.confidence_pct,
        aspect_ratio: (feat.aspect_ratio * 100.0).round() / 100.0,
        width_cm: (feat.width_cm * 10.0).round() / 10.0,
        height_cm: (feat.height_cm * 10.0).round() / 10.0,
        fill_ratio_pct: (feat.fill_ratio * 1000.0).round() / 10.0,
        contour_complexity: (feat.contour_complexity * 100.0).round() / 100.0,
        edge_density_pct: (feat.edge_density * 1000.0).round() / 10.0,
        sharpness_tenengrad: (feat.sharpness_tenengrad * 10.0).round() / 10.0,
        sharpness_laplacian_norm: (feat.sharpness_laplacian_norm * 10.0).round() / 10.0,
    })
}

#[tauri::command]
async fn evaluate_categories(
    folder: String,
) -> Result<Vec<algorithms::classifier::CategoryScore>, String> {
    tokio::task::spawn_blocking(move || {
        let mut classifier = get_prod_classifier().write().unwrap();
        if !classifier.trained && !classifier.train(false) {
            return Err("Treinamento de produção indisponível".into());
        }
        classifier
            .evaluate_folder(std::path::Path::new(&folder))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn teach_test_image(
    state: State<'_, AppState>,
    category: String,
    quality: String,
) -> Result<bool, String> {
    let snapshot = state.test_lab_image.read().unwrap().clone();
    let Some((filename, img)) = snapshot else {
        return Err("Nenhuma imagem carregada no Test Lab.".into());
    };
    tokio::task::spawn_blocking(move || {
        get_prod_classifier()
            .write()
            .unwrap()
            .learn_sample(&img, &category, &filename)?;
        get_quality_classifier()
            .write()
            .unwrap()
            .learn_sample(&img, &quality, &filename)
            .map_err(|e| format!("Categoria salva; falha ao ensinar a qualidade: {e}"))?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new())
        .register_uri_scheme_protocol("preview", |ctx, request| {
            let app = ctx.app_handle();
            let state = app.state::<AppState>();
            let uri_path = request.uri().path();

            let bytes_opt = if uri_path == "/roll-result" {
                state.roll_preview_png.read().unwrap().clone()
            } else if uri_path == "/test-lab" {
                state.test_lab_preview_png.read().unwrap().clone()
            } else if let Some(id_str) = uri_path.strip_prefix("/item/") {
                id_str
                    .parse::<usize>()
                    .ok()
                    .and_then(|id| state.thumbnails.read().unwrap().get(&id).cloned())
            } else {
                None
            };

            match bytes_opt {
                Some(bytes) => tauri::http::Response::builder()
                    .status(200)
                    .header("Content-Type", "image/png")
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Cache-Control", "no-store")
                    .body(bytes)
                    .unwrap(),
                None => tauri::http::Response::builder()
                    .status(404)
                    .header("Access-Control-Allow-Origin", "*")
                    .body(Vec::new())
                    .unwrap(),
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_images_from_folder,
            list_categories,
            update_item_category,
            update_item_quality,
            clear_folder_cache,
            run_roll_packer_cmd,
            cancel_current_task,
            get_system_metrics,
            get_classifier_overview,
            add_classifier_category,
            rename_classifier_category,
            delete_classifier_category,
            save_keyword_rule,
            change_training_dir,
            force_retrain_classifier,
            clear_classifier_cache,
            diagnose_test_image,
            teach_test_image,
            evaluate_categories,
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar PrintNest");
}

#[cfg(test)]
mod tests {
    use super::algorithms::classifier::{ImageClassifier, KeywordRulesEngine};
    use super::algorithms::image_ops::{cm_to_px, px_to_cm, remove_background};
    use super::algorithms::packing::{build_canvas, pack_strategy};
    use image::{Rgba, RgbaImage};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn test_keyword_rules_matching() {
        let engine = KeywordRulesEngine::new(None);
        let m1 = engine.match_filename("totem_3mm_sp_homem_aranha.png");
        assert!(m1.is_some());
        assert_eq!(m1.unwrap().0, "3mm sp");

        let m2 = engine.match_filename("placa_polionda_promocao.jpg");
        assert!(m2.is_some());
        assert_eq!(m2.unwrap().0, "poliondas");
    }

    #[test]
    fn test_cm_px_conversion() {
        assert_eq!(cm_to_px(2.54, 100), 100);
        assert!((px_to_cm(100, 100) - 2.54).abs() < 1e-6);
    }

    #[test]
    fn test_remove_bg_and_packing() {
        // Cria 2 artes sintéticas sobre fundo branco
        let mut img1 = RgbaImage::from_pixel(120, 180, Rgba([255, 255, 255, 255]));
        for y in 20..160 {
            for x in 20..100 {
                img1.put_pixel(x, y, Rgba([20, 120, 220, 255]));
            }
        }
        let clean1 = remove_background(&img1, 245, 5);
        assert_eq!(clean1.get_pixel(0, 0).0[3], 0);
        assert_eq!(clean1.get_pixel(50, 80).0[3], 255);

        // Classificador extrai features sem erro
        let feat = ImageClassifier::extract_features(&clean1).expect("features");
        assert!(feat.fill_ratio > 0.3 && feat.fill_ratio < 0.8);

        // Packing poligonal
        let cancel = AtomicBool::new(false);
        let res = pack_strategy(
            &[(0, clean1.clone()), (1, clean1.clone())],
            300,
            10,
            10,
            4,
            true,
            "balanced",
            true,
            &cancel,
        );
        assert_eq!(res.placements.len(), 2);
        let canvas = build_canvas(&res.placements, &res.target_images, res.final_w, res.final_h);
        assert_eq!(canvas.width() as usize, res.final_w);
    }
}
