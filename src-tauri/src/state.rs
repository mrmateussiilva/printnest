use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use fast_image_resize::FilterType;
use image::RgbaImage;
use sysinfo::{Pid, ProcessesToUpdate, System};

use crate::algorithms::image_ops::{resize_rgba, LoadedImageItem};

pub struct AppState {
    pub items: RwLock<Vec<LoadedImageItem>>,
    pub thumbnails: RwLock<HashMap<usize, Vec<u8>>>,
    pub roll_preview_png: RwLock<Option<Vec<u8>>>,
    pub test_lab_image: RwLock<Option<(String, RgbaImage)>>,
    pub test_lab_preview_png: RwLock<Option<Vec<u8>>>,
    pub preview_version: AtomicU64,
    pub cancel_flag: Arc<AtomicBool>,
    pub active_threads: Arc<AtomicUsize>,
    pub sys: Mutex<System>,
    pub pid: Pid,
}

impl AppState {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let pid = Pid::from_u32(std::process::id());
        sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        Self {
            items: RwLock::new(Vec::new()),
            thumbnails: RwLock::new(HashMap::new()),
            roll_preview_png: RwLock::new(None),
            test_lab_image: RwLock::new(None),
            test_lab_preview_png: RwLock::new(None),
            preview_version: AtomicU64::new(1),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            active_threads: Arc::new(AtomicUsize::new(0)),
            sys: Mutex::new(sys),
            pid,
        }
    }

    pub fn next_preview_version(&self) -> u64 {
        self.preview_version.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn encode_png_bytes(img: &RgbaImage, max_side: u32) -> Option<Vec<u8>> {
        use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
        use image::ImageEncoder;

        let w = img.width();
        let h = img.height();
        let resized = if w.max(h) > max_side {
            let scale = max_side as f64 / w.max(h) as f64;
            let nw = ((w as f64) * scale).round().max(1.0) as u32;
            let nh = ((h as f64) * scale).round().max(1.0) as u32;
            resize_rgba(img, nw, nh, FilterType::Bilinear)
        } else {
            img.clone()
        };

        let mut buf = Vec::with_capacity((resized.width() * resized.height()) as usize);
        let enc = PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, PngFilter::NoFilter);
        enc.write_image(
            resized.as_raw(),
            resized.width(),
            resized.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
        Some(buf)
    }
}
