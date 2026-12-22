use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use fast_image_resize::FilterType;
use image::{GrayImage, Luma, RgbaImage};
use imageproc::contours::find_contours;
use imageproc::edges::canny;
use once_cell::sync::Lazy;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::image_ops::{is_valid_image_ext, prepare_art, resize_rgba};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassificationResult {
    pub category: String,
    pub confidence_pct: f64,
    pub alternatives: Vec<(String, f64)>,
    pub rule_matched: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureVector {
    pub aspect_ratio: f64,
    #[serde(default = "default_one")]
    pub fill_ratio: f64,
    #[serde(default = "default_one")]
    pub contour_complexity: f64,
    #[serde(default)]
    pub edge_density: f64,
    #[serde(default)]
    pub sharpness_tenengrad: f64,
    #[serde(default)]
    pub sharpness_laplacian_norm: f64,
    #[serde(default)]
    pub hist: Vec<f32>,
    #[serde(default)]
    pub size: Vec<f64>,
    #[serde(default)]
    pub width_cm: f64,
    #[serde(default)]
    pub height_cm: f64,
}

fn default_one() -> f64 {
    1.0
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheFileSchema {
    category_names: Vec<String>,
    features: HashMap<String, Vec<FeatureVector>>,
}

pub fn get_app_config_dir() -> PathBuf {
    let dir = dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".ajudante_impressao");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn resolve_training_dir(default_windows_path: &str, local_dirname: &str) -> PathBuf {
    let win_path = PathBuf::from(default_windows_path);
    if cfg!(windows) && win_path.exists() {
        return win_path;
    }
    let local = PathBuf::from(".").join(local_dirname);
    if local.exists() {
        return local;
    }
    let fallback = get_app_config_dir().join(local_dirname);
    let _ = fs::create_dir_all(&fallback);
    fallback
}

pub struct KeywordRulesEngine {
    pub config_file: PathBuf,
    pub rules: HashMap<String, Vec<String>>,
}

impl KeywordRulesEngine {
    pub fn new(config_file: Option<PathBuf>) -> Self {
        let path = config_file.unwrap_or_else(|| get_app_config_dir().join("rules_keywords.json"));
        let mut engine = Self {
            config_file: path,
            rules: HashMap::new(),
        };
        engine.rules = engine.load_rules();
        engine
    }

    fn default_rules() -> HashMap<String, Vec<String>> {
        let mut m = HashMap::new();
        m.insert(
            "3mm sp".into(),
            vec![
                "3mm sp", "3mm_sp", "3mm-sp", "3mm", "sp", "sem pe", "sem_pe", "totem 3mm",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        );
        m.insert(
            "6mm cp".into(),
            vec![
                "6mm cp", "6mm_cp", "6mm-cp", "6mm", "cp", "com pe", "com_pe", "totem 6mm",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        );
        m.insert(
            "poliondas".into(),
            vec!["polionda", "poliondas", "placa polionda", "canelado"]
                .into_iter()
                .map(String::from)
                .collect(),
        );
        m.insert(
            "adesivo".into(),
            vec!["adesivo", "vinil", "rotulo", "etiqueta", "sticker"]
                .into_iter()
                .map(String::from)
                .collect(),
        );
        m.insert(
            "lona".into(),
            vec!["lona", "banner", "faixa", "backlight", "frontlight"]
                .into_iter()
                .map(String::from)
                .collect(),
        );
        m
    }

    fn load_rules(&self) -> HashMap<String, Vec<String>> {
        if self.config_file.exists() {
            if let Ok(content) = fs::read_to_string(&self.config_file) {
                if let Ok(parsed) = serde_json::from_str::<HashMap<String, Vec<String>>>(&content) {
                    return parsed;
                }
            }
        }
        let defaults = Self::default_rules();
        let _ = self.save_rules_map(&defaults);
        defaults
    }

    fn save_rules_map(&self, rules: &HashMap<String, Vec<String>>) -> std::io::Result<()> {
        if let Some(p) = self.config_file.parent() {
            fs::create_dir_all(p)?;
        }
        let json = serde_json::to_string_pretty(rules).unwrap_or_default();
        fs::write(&self.config_file, json)
    }

    fn normalize_text(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut prev_space = true;
        for ch in s.to_lowercase().chars() {
            if ch == '-' || ch == '_' || ch == '.' || ch.is_whitespace() {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(ch);
                prev_space = false;
            }
        }
        out.trim().to_string()
    }

    pub fn match_filename(&self, filename: &str) -> Option<(String, f64, String)> {
        if filename.is_empty() {
            return None;
        }
        let stem = Path::new(filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(filename);
        let name_norm = Self::normalize_text(stem);
        let tokens: HashSet<&str> = name_norm.split_whitespace().collect();

        let mut best: Option<(String, f64, String)> = None;
        let mut highest_score = 0.0f64;

        for (category, keywords) in &self.rules {
            for kw in keywords {
                let kw_norm = Self::normalize_text(kw);
                let kw_tokens: Vec<&str> = kw_norm.split_whitespace().collect();

                if kw_tokens.len() > 1 && name_norm.contains(&kw_norm) {
                    let score = (0.98 + (kw_norm.len() as f64) * 0.001).min(0.99);
                    if score > highest_score {
                        highest_score = score;
                        best = Some((category.clone(), score, kw.clone()));
                    }
                } else if kw_tokens.len() == 1 && tokens.contains(kw_norm.as_str()) {
                    let score = if kw_norm.len() <= 2 { 0.92 } else { 0.96 };
                    if score > highest_score {
                        highest_score = score;
                        best = Some((category.clone(), score, kw.clone()));
                    }
                } else if kw_norm.len() >= 3 && name_norm.contains(&kw_norm) {
                    let score = 0.85;
                    if score > highest_score {
                        highest_score = score;
                        best = Some((category.clone(), score, kw.clone()));
                    }
                }
            }
        }

        best
    }
}

#[derive(Serialize)]
pub struct CategoryScore {
    category: String,
    correct: usize,
    evaluated: usize,
    unreadable: usize,
}

pub struct ImageClassifier {
    pub training_dir: PathBuf,
    pub name: String,
    pub features: HashMap<String, Vec<FeatureVector>>,
    pub category_names: Vec<String>,
    pub trained: bool,
    pub cache_file: PathBuf,
    pub rules_engine: KeywordRulesEngine,
}

impl ImageClassifier {
    pub fn new(training_dir: PathBuf, name: &str) -> Self {
        let cache_file = get_app_config_dir().join(format!("cache_v2_{}.json", name.to_lowercase()));
        Self {
            training_dir,
            name: name.to_string(),
            features: HashMap::new(),
            category_names: Vec::new(),
            trained: false,
            cache_file,
            rules_engine: KeywordRulesEngine::new(None),
        }
    }

    fn is_quality(&self) -> bool {
        self.training_dir
            .to_string_lossy()
            .to_lowercase()
            .contains("qualidade")
            || self.name.to_lowercase().contains("qualidade")
    }

    fn load_from_cache(&mut self) -> bool {
        if !self.cache_file.exists() {
            return false;
        }
        let Ok(content) = fs::read_to_string(&self.cache_file) else {
            return false;
        };
        let Ok(data) = serde_json::from_str::<CacheFileSchema>(&content) else {
            return false;
        };
        if data.features.is_empty() {
            return false;
        }
        self.category_names = if data.category_names.is_empty() {
            data.features.keys().cloned().collect()
        } else {
            data.category_names
        };
        self.features = data.features;
        self.trained = true;
        true
    }

    fn save_to_cache(&self) {
        if let Some(p) = self.cache_file.parent() {
            let _ = fs::create_dir_all(p);
        }
        let schema = CacheFileSchema {
            category_names: self.category_names.clone(),
            features: self.features.clone(),
        };
        if let Ok(json) = serde_json::to_string(&schema) {
            let _ = fs::write(&self.cache_file, json);
        }
    }

    pub fn extract_features(img: &RgbaImage) -> Option<FeatureVector> {
        let w_orig = img.width();
        let h_orig = img.height();
        if w_orig == 0 || h_orig == 0 {
            return None;
        }

        let aspect_ratio = w_orig as f64 / h_orig.max(1) as f64;
        let width_cm = (w_orig as f64 / 100.0) * 2.54;
        let height_cm = (h_orig as f64 / 100.0) * 2.54;

        let thumb_size = 400.0f64;
        let scale = (thumb_size / (w_orig.max(h_orig) as f64)).min(1.0);
        let aw = ((w_orig as f64) * scale).max(16.0) as u32;
        let ah = ((h_orig as f64) * scale).max(16.0) as u32;
        let resized = resize_rgba(img, aw, ah, FilterType::Bilinear);

        let total_pixels = (aw as usize * ah as usize).max(1);
        let raw = resized.as_raw();

        // 1. Fill Ratio + Máscara alfa + Grayscale + Histograma HSV 8x8x8
        let mut non_zero_alpha = 0usize;
        let mut alpha_mask = GrayImage::new(aw, ah);
        let mut gray = GrayImage::new(aw, ah);
        let mut hist = vec![0.0f32; 512];

        for y in 0..ah {
            for x in 0..aw {
                let idx = ((y * aw + x) as usize) * 4;
                let r = raw[idx];
                let g = raw[idx + 1];
                let b = raw[idx + 2];
                let a = raw[idx + 3];

                if a > 20 {
                    non_zero_alpha += 1;
                    alpha_mask.put_pixel(x, y, Luma([255]));
                }

                // Luminância BT.601 (igual cv2.COLOR_BGR2GRAY)
                let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32).round() as u8;
                gray.put_pixel(x, y, Luma([lum]));

                // RGB -> HSV (padrão OpenCV: H in [0,180), S in [0,256), V in [0,256))
                let rf = r as f32 / 255.0;
                let gf = g as f32 / 255.0;
                let bf = b as f32 / 255.0;
                let cmax = rf.max(gf).max(bf);
                let cmin = rf.min(gf).min(bf);
                let delta = cmax - cmin;

                let h_deg = if delta < 1e-6 {
                    0.0
                } else if (cmax - rf).abs() < 1e-6 {
                    60.0 * (((gf - bf) / delta).rem_euclid(6.0))
                } else if (cmax - gf).abs() < 1e-6 {
                    60.0 * (((bf - rf) / delta) + 2.0)
                } else {
                    60.0 * (((rf - gf) / delta) + 4.0)
                };
                let h_cv = (h_deg * 0.5).clamp(0.0, 179.999);
                let s_cv = if cmax > 1e-6 { (delta / cmax) * 255.0 } else { 0.0 };
                let v_cv = cmax * 255.0;

                let hb = ((h_cv / 180.0) * 8.0).floor().clamp(0.0, 7.0) as usize;
                let sb = ((s_cv / 256.0) * 8.0).floor().clamp(0.0, 7.0) as usize;
                let vb = ((v_cv / 256.0) * 8.0).floor().clamp(0.0, 7.0) as usize;
                hist[hb * 64 + sb * 8 + vb] += 1.0;
            }
        }

        // Normalização L2 do histograma (padrão cv2.normalize)
        let norm_sq: f32 = hist.iter().map(|v| v * v).sum();
        if norm_sq > 0.0 {
            let inv = 1.0 / norm_sq.sqrt();
            for v in &mut hist {
                *v *= inv;
            }
        }

        let fill_ratio = non_zero_alpha as f64 / total_pixels as f64;

        // 2. Complexidade de Contorno
        let contours = find_contours::<i32>(&alpha_mask);
        let contour_complexity = contours
            .iter()
            .filter(|c| c.points.len() >= 3)
            .map(|c| {
                let area = polygon_area(&c.points);
                let perim = polygon_perimeter(&c.points);
                (area, perim)
            })
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(area, perim)| perim / (area.max(1.0).sqrt() * 2.0))
            .unwrap_or(1.0);

        // 3. Densidade de Bordas (Canny)
        let edges = canny(&gray, 50.0, 150.0);
        let edge_count = edges.as_raw().iter().filter(|&&p| p > 0).count();
        let edge_density = edge_count as f64 / total_pixels as f64;

        // 4. Nitidez Tenengrad (Sobel 3x3) e Laplaciana Normalizada
        let (sharpness_tenengrad, sharpness_laplacian_norm) = compute_sharpness_metrics(&gray);

        Some(FeatureVector {
            aspect_ratio,
            fill_ratio,
            contour_complexity,
            edge_density,
            sharpness_tenengrad,
            sharpness_laplacian_norm,
            hist,
            size: vec![w_orig as f64, h_orig as f64],
            width_cm,
            height_cm,
        })
    }

    pub fn train(&mut self, force: bool) -> bool {
        if !force && self.load_from_cache() {
            return true;
        }
        if !self.training_dir.exists() {
            return false;
        }

        let categories: Vec<String> = match fs::read_dir(&self.training_dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') { None } else { Some(name) }
                })
                .collect(),
            Err(_) => return false,
        };

        self.category_names = categories.clone();
        self.features.clear();

        for cat in &categories {
            let cat_dir = self.training_dir.join(cat);
            let files: Vec<PathBuf> = fs::read_dir(&cat_dir)
                .ok()
                .map(|rd| {
                    rd.filter_map(|e| e.ok())
                        .map(|e| e.path())
                        .filter(|p| p.is_file() && is_valid_image_ext(p))
                        .collect()
                })
                .unwrap_or_default();

            let feats: Vec<FeatureVector> = files
                .par_iter()
                .filter_map(|p| {
                    // Samples saved by learn_sample already contain the prepared raster.
                    let im = if p.file_name()?.to_str()?.ends_with("_learned.png") {
                        image::open(p).ok()?.to_rgba8()
                    } else {
                        prepare_art(p, 245).ok()?
                    };
                    Self::extract_features(&im)
                })
                .collect();

            self.features.insert(cat.clone(), feats);
        }

        self.trained = true;
        self.save_to_cache();
        true
    }

    fn compute_distance(f1: &FeatureVector, f2: &FeatureVector, is_quality: bool) -> f64 {
        let ar_dist = (f1.aspect_ratio - f2.aspect_ratio).abs();
        let fill_dist = (f1.fill_ratio - f2.fill_ratio).abs();
        let edge_dist = (f1.edge_density - f2.edge_density).abs();
        let complexity_dist = (f1.contour_complexity - f2.contour_complexity).abs();

        // Chi-Square histogram distance (OpenCV HISTCMP_CHISQR)
        let mut hist_dist = 0.0f64;
        let len = f1.hist.len().min(f2.hist.len());
        for i in 0..len {
            let a = f1.hist[i] as f64;
            let b = f2.hist[i] as f64;
            if a.abs() > 1e-9 {
                let d = a - b;
                hist_dist += (d * d) / a;
            }
        }

        let sharp_ten_dist = (f1.sharpness_tenengrad.ln_1p() - f2.sharpness_tenengrad.ln_1p()).abs();
        let sharp_lap_dist =
            (f1.sharpness_laplacian_norm.ln_1p() - f2.sharpness_laplacian_norm.ln_1p()).abs();

        if is_quality {
            (sharp_ten_dist * 25.0)
                + (sharp_lap_dist * 20.0)
                + (hist_dist / 600.0)
                + (edge_dist * 15.0)
                + (ar_dist * 2.0)
        } else {
            let mut dim_dist = 0.0;
            if f1.width_cm > 0.0 && f2.width_cm > 0.0 {
                let dw = (f1.width_cm - f2.width_cm).abs() / f1.width_cm.max(1.0);
                let dh = (f1.height_cm - f2.height_cm).abs() / f1.height_cm.max(1.0);
                dim_dist = (dw + dh) * 5.0;
            }
            (ar_dist * 14.0)
                + (fill_dist * 18.0)
                + (complexity_dist * 10.0)
                + (edge_dist * 8.0)
                + (hist_dist / 900.0)
                + (sharp_ten_dist * 2.0)
                + dim_dist
        }
    }

    pub fn classify_with_details(
        &self,
        img: &RgbaImage,
        filename: Option<&str>,
    ) -> ClassificationResult {
        let is_qual = self.is_quality();
        let rule_match = if !is_qual {
            filename.and_then(|f| self.rules_engine.match_filename(f))
        } else {
            None
        };

        let Some(new_feat) = Self::extract_features(img) else {
            return ClassificationResult {
                category: "N/A".into(),
                confidence_pct: 0.0,
                alternatives: Vec::new(),
                rule_matched: None,
            };
        };

        // Se regra explícita de palavra-chave casou, prioridade máxima
        if let Some((cat, conf, kw)) = rule_match {
            return ClassificationResult {
                category: cat,
                confidence_pct: (conf * 100.0).min(99.9),
                alternatives: Vec::new(),
                rule_matched: Some(kw),
            };
        }

        // KNN ponderado
        let mut all_dists: Vec<(f64, String)> = Vec::new();
        for (cat, feats) in &self.features {
            let name_boost = if let Some(fname) = filename {
                if fname.to_lowercase().contains(&cat.to_lowercase()) {
                    0.05
                } else {
                    1.0
                }
            } else {
                1.0
            };
            for f in feats {
                let d = Self::compute_distance(&new_feat, f, is_qual) * name_boost;
                all_dists.push((d, cat.clone()));
            }
        }

        if all_dists.is_empty() {
            return ClassificationResult {
                category: if is_qual { "Boa".into() } else { "Geral".into() },
                confidence_pct: 0.0,
                alternatives: Vec::new(),
                rule_matched: None,
            };
        }

        all_dists.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let k = 5usize.min(all_dists.len());
        let mut weights: HashMap<String, f64> = HashMap::new();
        for (d, cat) in all_dists.iter().take(k) {
            *weights.entry(cat.clone()).or_insert(0.0) += 1.0 / (d + 0.05);
        }

        let total_w: f64 = weights.values().sum::<f64>().max(1e-9);
        let mut ranked: Vec<(String, f64)> = weights
            .into_iter()
            .map(|(cat, w)| (cat, ((w / total_w) * 100.0).min(99.9)))
            .collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let (best_cat, best_conf) = ranked
            .first()
            .cloned()
            .unwrap_or_else(|| ("Geral".into(), 0.0));
        let alternatives = ranked.into_iter().skip(1).take(3).collect();

        ClassificationResult {
            category: best_cat,
            confidence_pct: (best_conf * 10.0).round() / 10.0,
            alternatives,
            rule_matched: None,
        }
    }

    /// Aprendizado incremental em tempo real (RAM + cache JSON + arquivo em disco).
    pub fn learn_sample(
        &mut self,
        img: &RgbaImage,
        category: &str,
        filename: &str,
    ) -> Result<(), String> {
        if Path::new(category).file_name().and_then(|s| s.to_str()) != Some(category) {
            return Err("Nome de categoria inválido".into());
        }
        let feat = Self::extract_features(img).ok_or("Amostra sem características visuais")?;
        let folder = self.training_dir.join(category);
        fs::create_dir_all(&folder)
            .map_err(|e| format!("Falha ao acessar {}: {e}", folder.display()))?;
        let stem = Path::new(filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("sample");
        let dest = folder.join(format!("{stem}_learned.png"));
        let replaces_sample = dest.exists();
        let temp = tempfile::NamedTempFile::new_in(&folder).map_err(|e| e.to_string())?;
        img.write_to(&mut temp.as_file(), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        temp.persist(&dest)
            .map_err(|e| format!("Falha ao salvar {}: {e}", dest.display()))?;
        if replaces_sample || !self.trained {
            return self
                .train(true)
                .then_some(())
                .ok_or_else(|| "Amostra salva; falha ao reler o treinamento".into());
        }

        if !self.category_names.iter().any(|c| c == category) {
            self.category_names.push(category.to_string());
        }
        self.features
            .entry(category.to_string())
            .or_default()
            .push(feat);
        self.trained = true;
        self.save_to_cache();

        Ok(())
    }

    pub fn evaluate_folder(&self, folder: &Path) -> anyhow::Result<Vec<CategoryScore>> {
        let root = folder.canonicalize()?;
        let training = self.training_dir.canonicalize()?;
        anyhow::ensure!(
            !root.starts_with(&training) && !training.starts_with(&root),
            "Escolha pedidos separados da pasta de treinamento"
        );
        let mut scores = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let category = entry.file_name().to_string_lossy().into_owned();
            let mut score = CategoryScore {
                category,
                correct: 0,
                evaluated: 0,
                unreadable: 0,
            };
            for entry in fs::read_dir(entry.path())? {
                let file = entry?;
                if !file.file_type()?.is_file() || !is_valid_image_ext(&file.path()) {
                    continue;
                }
                match prepare_art(&file.path(), 245) {
                    Ok(image) => {
                        let filename = file.file_name();
                        let result = self.classify_with_details(&image, filename.to_str());
                        score.correct += usize::from(result.category == score.category);
                        score.evaluated += 1;
                    }
                    Err(_) => score.unreadable += 1,
                }
            }
            if score.evaluated + score.unreadable > 0 {
                scores.push(score);
            }
        }
        anyhow::ensure!(
            !scores.is_empty(),
            "Coloque as artes em subpastas com os nomes das categorias corretas"
        );
        scores.sort_by(|a, b| a.category.cmp(&b.category));
        Ok(scores)
    }

    pub fn list_categories(&mut self) -> Vec<String> {
        if !self.trained {
            self.load_from_cache();
        }
        let mut cats: Vec<String> = self.category_names.clone();
        for k in self.rules_engine.rules.keys() {
            if !cats.contains(k) {
                cats.push(k.clone());
            }
        }
        cats.sort();
        cats
    }

    pub fn add_category(&mut self, name: &str) -> Result<(), String> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err("Nome de categoria inválido.".into());
        }
        if !self.trained {
            self.load_from_cache();
        }
        let cat_dir = self.training_dir.join(clean);
        let _ = fs::create_dir_all(&cat_dir);
        if !self.category_names.iter().any(|c| c == clean) {
            self.category_names.push(clean.to_string());
        }
        self.features.entry(clean.to_string()).or_default();
        self.trained = true;
        self.save_to_cache();
        Ok(())
    }

    pub fn rename_category(&mut self, old_name: &str, new_name: &str) -> Result<(), String> {
        let new_clean = new_name.trim();
        if new_clean.is_empty() || old_name == new_clean {
            return Err("Novo nome inválido.".into());
        }
        if !self.trained {
            self.load_from_cache();
        }
        let old_dir = self.training_dir.join(old_name);
        let new_dir = self.training_dir.join(new_clean);
        if old_dir.exists() && !new_dir.exists() {
            let _ = fs::rename(&old_dir, &new_dir);
        }
        for c in &mut self.category_names {
            if c == old_name {
                *c = new_clean.to_string();
            }
        }
        if let Some(feats) = self.features.remove(old_name) {
            self.features
                .entry(new_clean.to_string())
                .or_default()
                .extend(feats);
        }
        if let Some(kws) = self.rules_engine.rules.remove(old_name) {
            self.rules_engine
                .rules
                .insert(new_clean.to_string(), kws);
            let _ = self.rules_engine.save_rules_map(&self.rules_engine.rules);
        }
        self.save_to_cache();
        Ok(())
    }

    pub fn delete_category(&mut self, name: &str) -> Result<(), String> {
        if !self.trained {
            self.load_from_cache();
        }
        let cat_dir = self.training_dir.join(name);
        if cat_dir.exists() {
            let _ = fs::remove_dir_all(&cat_dir);
        }
        self.category_names.retain(|c| c != name);
        self.features.remove(name);
        if self.rules_engine.rules.remove(name).is_some() {
            let _ = self.rules_engine.save_rules_map(&self.rules_engine.rules);
        }
        self.save_to_cache();
        Ok(())
    }

    pub fn save_rule(&mut self, category: &str, keywords: Vec<String>) -> Result<(), String> {
        let clean: Vec<String> = keywords
            .into_iter()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .collect();
        self.rules_engine.rules.insert(category.to_string(), clean);
        self.rules_engine
            .save_rules_map(&self.rules_engine.rules)
            .map_err(|e| e.to_string())
    }

    pub fn clear_cache_file(&mut self) {
        if self.cache_file.exists() {
            let _ = fs::remove_file(&self.cache_file);
        }
        self.trained = false;
        self.features.clear();
    }

    pub fn set_training_dir(&mut self, new_dir: PathBuf) -> bool {
        self.training_dir = new_dir;
        self.train(true)
    }
}

fn polygon_area(pts: &[imageproc::point::Point<i32>]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for i in 0..pts.len() {
        let j = (i + 1) % pts.len();
        sum += (pts[i].x as f64) * (pts[j].y as f64) - (pts[j].x as f64) * (pts[i].y as f64);
    }
    (sum * 0.5).abs()
}

fn polygon_perimeter(pts: &[imageproc::point::Point<i32>]) -> f64 {
    if pts.len() < 2 {
        return 0.0;
    }
    let mut p = 0.0f64;
    for i in 0..pts.len() {
        let j = (i + 1) % pts.len();
        let dx = (pts[j].x - pts[i].x) as f64;
        let dy = (pts[j].y - pts[i].y) as f64;
        p += (dx * dx + dy * dy).sqrt();
    }
    p
}

fn compute_sharpness_metrics(gray: &GrayImage) -> (f64, f64) {
    let w = gray.width() as usize;
    let h = gray.height() as usize;
    if w < 3 || h < 3 {
        return (0.0, 0.0);
    }
    let raw = gray.as_raw();
    let n = (w * h) as f64;

    // Média e desvio padrão de luminância
    let mean_lum: f64 = raw.iter().map(|&v| v as f64).sum::<f64>() / n;
    let var_lum: f64 = raw
        .iter()
        .map(|&v| {
            let d = v as f64 - mean_lum;
            d * d
        })
        .sum::<f64>()
        / n;
    let contrast = var_lum.sqrt().max(1.0);

    let mut sum_grad = 0.0f64;
    let mut lap_sum = 0.0f64;
    let mut lap_sq_sum = 0.0f64;
    let inner_count = ((w - 2) * (h - 2)) as f64;

    for y in 1..(h - 1) {
        let r0 = (y - 1) * w;
        let r1 = y * w;
        let r2 = (y + 1) * w;
        for x in 1..(w - 1) {
            let tl = raw[r0 + x - 1] as f64;
            let tc = raw[r0 + x] as f64;
            let tr = raw[r0 + x + 1] as f64;
            let ml = raw[r1 + x - 1] as f64;
            let mc = raw[r1 + x] as f64;
            let mr = raw[r1 + x + 1] as f64;
            let bl = raw[r2 + x - 1] as f64;
            let bc = raw[r2 + x] as f64;
            let br = raw[r2 + x + 1] as f64;

            // Sobel 3x3
            let gx = -tl + tr - 2.0 * ml + 2.0 * mr - bl + br;
            let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
            sum_grad += (gx * gx + gy * gy).sqrt();

            // Laplaciano 4-conexo (padrão cv2.Laplacian ksize=1)
            let lap = tc + ml + mr + bc - 4.0 * mc;
            lap_sum += lap;
            lap_sq_sum += lap * lap;
        }
    }

    let tenengrad = sum_grad / inner_count.max(1.0);
    let lap_mean = lap_sum / inner_count.max(1.0);
    let lap_var = (lap_sq_sum / inner_count.max(1.0) - lap_mean * lap_mean).max(0.0);
    let lap_norm = lap_var / contrast;

    (tenengrad, lap_norm)
}

static PROD_CLASSIFIER: Lazy<RwLock<ImageClassifier>> = Lazy::new(|| {
    let dir = resolve_training_dir(r"Z:\IMPRESSÃO DE TOTENS\treinamentos", "treinamentos");
    RwLock::new(ImageClassifier::new(dir, "producao"))
});

static QUALITY_CLASSIFIER: Lazy<RwLock<ImageClassifier>> = Lazy::new(|| {
    let dir = resolve_training_dir(r"Z:\IMPRESSÃO DE TOTENS\qualidade", "qualidade");
    RwLock::new(ImageClassifier::new(dir, "qualidade"))
});

pub fn get_prod_classifier() -> &'static RwLock<ImageClassifier> {
    &PROD_CLASSIFIER
}

pub fn get_quality_classifier() -> &'static RwLock<ImageClassifier> {
    &QUALITY_CLASSIFIER
}

#[cfg(test)]
mod training_tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn persisted_examples_match_inference_and_evaluation_is_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let training = dir.path().join("training");
        let validation = dir.path().join("validation");
        let category = "exemplo";
        for folder in [&training, &validation] {
            fs::create_dir_all(folder.join(category)).unwrap();
        }
        let raw = RgbaImage::from_fn(80, 60, |x, y| {
            if (10..54).contains(&x) && (4..45).contains(&y) {
                Rgba([20, 40, 80, 255])
            } else {
                Rgba([255; 4])
            }
        });
        let sample = training.join(category).join("original.png");
        raw.save(&sample).unwrap();
        let mut cls = ImageClassifier::new(training.clone(), "teste");
        cls.cache_file = dir.path().join("cache.json");
        assert!(cls.train(true));
        let prepared = prepare_art(&sample, 245).unwrap();
        let expected = ImageClassifier::extract_features(&prepared).unwrap();
        assert_eq!(cls.features[category][0].width_cm, expected.width_cm);
        cls.learn_sample(&prepared, category, "novo.png").unwrap();
        cls.learn_sample(&prepared, category, "novo.png").unwrap();
        assert_eq!(cls.features[category].len(), 2);
        raw.save(validation.join(category).join("pedido.png"))
            .unwrap();
        fs::write(validation.join(category).join("ilegivel.png"), b"x").unwrap();
        assert!(cls.evaluate_folder(&training).is_err());
        let scores = cls.evaluate_folder(&validation).unwrap();
        assert_eq!(
            (scores[0].correct, scores[0].evaluated, scores[0].unreadable),
            (1, 1, 1)
        );
        fs::write(training.join("indisponivel"), b"x").unwrap();
        assert!(cls
            .learn_sample(&prepared, "indisponivel", "pedido.png")
            .is_err());
        assert!(!cls.features.contains_key("indisponivel"));
    }
}
