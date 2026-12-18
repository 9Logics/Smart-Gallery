use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use serde::{Deserialize, Serialize};
use crate::config::AppConfig;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanStatus {
    pub status: String, // "idle" or "scanning"
    pub processed: usize,
    pub total: usize,
    pub current_file: String,
    pub phase: String,
    pub cancel_requested: bool,
    pub queue_count: usize,
}

impl Default for ScanStatus {
    fn default() -> Self {
        Self {
            status: "idle".to_string(),
            processed: 0,
            total: 0,
            current_file: String::new(),
            phase: String::new(),
            cancel_requested: false,
            queue_count: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HeroOverrides {
    #[serde(default)]
    pub whitelist: Vec<String>,
    #[serde(default)]
    pub blacklist: Vec<String>,
}

#[derive(Clone)]
pub struct ApiCacheEntry {
    pub created_at: Instant,
    pub body: Vec<u8>,
    pub content_type: String,
}

pub struct ScanJob {
    pub scan_type: String,
    pub task: Box<dyn FnOnce(AppState) + Send>,
}

pub type DbPool = Pool<SqliteConnectionManager>;

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db_pool: DbPool,
    pub scan_status: Arc<RwLock<ScanStatus>>,
    pub scan_queue: Arc<Mutex<VecDeque<ScanJob>>>,
    pub queue_worker_running: Arc<AtomicBool>,
    pub hero_cache: Arc<RwLock<HashMap<String, bool>>>,
    pub hero_save_lock: Arc<Mutex<()>>,
    pub geocode_lock: Arc<Mutex<Option<Instant>>>,
    pub scan_root_cache: Arc<Mutex<(Option<PathBuf>, Option<Instant>)>>,
    pub api_cache: Arc<Mutex<HashMap<String, ApiCacheEntry>>>,
    pub face_engine: Arc<Mutex<Option<crate::ai::face::FaceEngine>>>,
    pub clip_text: Arc<Mutex<Option<crate::ai::clip::ClipTextEngine>>>,
    pub clip_vision: Arc<Mutex<Option<crate::ai::clip::ClipVisionEngine>>>,
}

impl AppState {
    pub fn new(config: AppConfig, db_pool: DbPool) -> Self {
        let hero_cache = Self::load_hero_cache_from_disk(&config.hero_cache_path);
        Self {
            config,
            db_pool,
            scan_status: Arc::new(RwLock::new(ScanStatus::default())),
            scan_queue: Arc::new(Mutex::new(VecDeque::new())),
            queue_worker_running: Arc::new(AtomicBool::new(false)),
            hero_cache: Arc::new(RwLock::new(hero_cache)),
            hero_save_lock: Arc::new(Mutex::new(())),
            geocode_lock: Arc::new(Mutex::new(None)),
            scan_root_cache: Arc::new(Mutex::new((None, None))),
            api_cache: Arc::new(Mutex::new(HashMap::new())),
            face_engine: Arc::new(Mutex::new(None)),
            clip_text: Arc::new(Mutex::new(None)),
            clip_vision: Arc::new(Mutex::new(None)),
        }
    }

    pub fn maybe_unload_idle_clip(&self) {
        if let Ok(mut guard) = self.clip_text.try_lock() {
            if let Some(ref clip) = *guard {
                if clip.last_used.elapsed() >= Duration::from_secs(300) {
                    *guard = None;
                    tracing::info!("Unloaded idle CLIP text engine after 300s inactivity");
                }
            }
        }
        if let Ok(mut guard) = self.clip_vision.try_lock() {
            if let Some(ref clip) = *guard {
                if clip.last_used.elapsed() >= Duration::from_secs(300) {
                    *guard = None;
                    tracing::info!("Unloaded idle CLIP vision engine after 300s inactivity");
                }
            }
        }
    }

    fn load_hero_cache_from_disk(path: &Path) -> HashMap<String, bool> {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, bool>>(&content) {
                return map;
            }
        }
        HashMap::new()
    }

    pub fn save_hero_cache(&self) {
        let _guard = self.hero_save_lock.lock().unwrap();
        let snapshot = self.hero_cache.read().unwrap().clone();
        if let Some(parent) = self.config.hero_cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp_path = self.config.hero_cache_path.with_extension("json.tmp");
        if let Ok(json_bytes) = serde_json::to_vec(&snapshot) {
            if std::fs::write(&tmp_path, json_bytes).is_ok() {
                let _ = std::fs::rename(&tmp_path, &self.config.hero_cache_path);
            }
        }
    }

    pub fn load_hero_overrides(&self) -> HeroOverrides {
        if let Ok(content) = std::fs::read_to_string(&self.config.hero_overrides_path) {
            if let Ok(ov) = serde_json::from_str::<HeroOverrides>(&content) {
                return ov;
            }
        }
        HeroOverrides::default()
    }

    pub fn save_hero_overrides(&self, data: &HeroOverrides) {
        if let Some(parent) = self.config.hero_overrides_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp_path = self.config.hero_overrides_path.with_extension("json.tmp");
        if let Ok(json_bytes) = serde_json::to_vec(data) {
            if std::fs::write(&tmp_path, json_bytes).is_ok() {
                let _ = std::fs::rename(&tmp_path, &self.config.hero_overrides_path);
            }
        }
    }

    pub fn clear_api_cache(&self) {
        if let Ok(mut cache) = self.api_cache.lock() {
            cache.clear();
        }
    }

    pub fn get_cached_api(&self, key: &str, max_age_secs: u64) -> Option<(Vec<u8>, String)> {
        let mut cache = self.api_cache.lock().ok()?;
        if let Some(entry) = cache.get(key) {
            if entry.created_at.elapsed() < Duration::from_secs(max_age_secs) {
                return Some((entry.body.clone(), entry.content_type.clone()));
            }
        }
        cache.remove(key);
        None
    }

    pub fn store_cached_api(&self, key: String, body: Vec<u8>, content_type: String) {
        const MAX_ENTRIES: usize = 32;
        const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
        if body.len() > MAX_BODY_BYTES {
            return;
        }
        if let Ok(mut cache) = self.api_cache.lock() {
            cache.insert(
                key,
                ApiCacheEntry {
                    created_at: Instant::now(),
                    body,
                    content_type,
                },
            );
            while cache.len() > MAX_ENTRIES {
                if let Some(oldest_key) = cache
                    .iter()
                    .min_by_key(|(_, v)| v.created_at)
                    .map(|(k, _)| k.clone())
                {
                    cache.remove(&oldest_key);
                } else {
                    break;
                }
            }
        }
    }

    pub fn invalidate_scan_root_cache(&self) {
        if let Ok(mut guard) = self.scan_root_cache.lock() {
            *guard = (None, None);
        }
    }

    pub fn get_scan_root(&self) -> Option<PathBuf> {
        {
            let guard = self.scan_root_cache.lock().ok()?;
            if let (Some(ref p), Some(at)) = *guard {
                if at.elapsed() < Duration::from_secs(30) {
                    return Some(p.clone());
                }
            }
        }

        let conn = self.db_pool.get().ok()?;
        let val: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'scan_folder'",
                [],
                |row| row.get(0),
            )
            .ok();

        let folder = val.filter(|s| !s.trim().is_empty())?;
        let resolved = std::fs::canonicalize(&folder).unwrap_or_else(|_| PathBuf::from(&folder));

        if let Ok(mut guard) = self.scan_root_cache.lock() {
            *guard = (Some(resolved.clone()), Some(Instant::now()));
        }
        Some(resolved)
    }

    pub fn is_path_authorized(&self, target: &Path) -> bool {
        let Some(root) = self.get_scan_root() else {
            return false;
        };
        AppConfig::is_path_in_dir(&root, target)
    }

    pub fn set_scan_idle(&self, phase: &str) {
        let more_work = self
            .scan_queue
            .lock()
            .map(|q| q.len() > 1)
            .unwrap_or(false);
        if let Ok(mut st) = self.scan_status.write() {
            if more_work {
                st.status = "scanning".to_string();
                st.phase = "Starting next job...".to_string();
            } else {
                st.status = "idle".to_string();
                st.phase = phase.to_string();
                st.cancel_requested = false;
            }
        }
    }

    pub fn is_cancel_requested(&self) -> bool {
        self.scan_status
            .read()
            .map(|st| st.cancel_requested)
            .unwrap_or(false)
    }

    pub fn is_scanning(&self) -> bool {
        self.scan_status
            .read()
            .map(|st| st.status == "scanning")
            .unwrap_or(false)
    }

    pub fn update_scan_progress(&self, phase: Option<&str>, processed: Option<usize>, total: Option<usize>, current_file: Option<&str>) {
        if let Ok(mut st) = self.scan_status.write() {
            if let Some(p) = phase {
                st.phase = p.to_string();
            }
            if let Some(pr) = processed {
                st.processed = pr;
            }
            if let Some(t) = total {
                st.total = t;
            }
            if let Some(cf) = current_file {
                st.current_file = cf.to_string();
            }
        }
    }

    pub fn begin_scan(&self, phase: &str, total: usize) {
        if let Ok(mut st) = self.scan_status.write() {
            st.status = "scanning".to_string();
            st.cancel_requested = false;
            st.phase = phase.to_string();
            st.processed = 0;
            st.total = total;
            st.current_file.clear();
        }
    }

    pub fn queue_scan<F>(&self, scan_type: &str, task: F) -> bool
    where
        F: FnOnce(AppState) + Send + 'static,
    {
        {
            let mut queue = self.scan_queue.lock().unwrap();
            if queue.iter().any(|job| job.scan_type == scan_type) {
                return false;
            }
            queue.push_back(ScanJob {
                scan_type: scan_type.to_string(),
                task: Box::new(task),
            });
        }

        // Start queue worker if not running
        if !self.queue_worker_running.swap(true, Ordering::SeqCst) {
            let state = self.clone();
            std::thread::spawn(move || {
                loop {
                    let task_fn = {
                        let mut queue = state.scan_queue.lock().unwrap();
                        if let Some(front) = queue.front_mut() {
                            // Keep placeholder in queue while executing so duplicate jobs of same type cannot be queued
                            Some(std::mem::replace(
                                &mut front.task,
                                Box::new(|_| {}),
                            ))
                        } else {
                            state.queue_worker_running.store(false, Ordering::SeqCst);
                            None
                        }
                    };

                    let Some(task) = task_fn else {
                        break;
                    };

                    let st_for_task = state.clone();
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                        task(st_for_task);
                    }));

                    let more_work = {
                        let mut queue = state.scan_queue.lock().unwrap();
                        queue.pop_front();
                        !queue.is_empty()
                    };

                    if let Ok(mut st) = state.scan_status.write() {
                        if more_work {
                            st.status = "scanning".to_string();
                            st.phase = "Starting next job...".to_string();
                        } else {
                            st.status = "idle".to_string();
                            st.phase = "Idle".to_string();
                            st.cancel_requested = false;
                        }
                    }
                    state.clear_api_cache();
                }
            });
        }
        true
    }

    pub fn scan_status_snapshot(&self) -> ScanStatus {
        let mut st = self.scan_status.read().unwrap().clone();
        let q_len = self.scan_queue.lock().map(|q| q.len()).unwrap_or(0);
        st.queue_count = if q_len > 0 { q_len - 1 } else { 0 };
        st
    }

    pub fn cancel_scans(&self) -> bool {
        if let Ok(mut queue) = self.scan_queue.lock() {
            while queue.len() > 1 {
                queue.pop_back();
            }
        }
        if let Ok(mut st) = self.scan_status.write() {
            if st.status == "scanning" {
                st.cancel_requested = true;
                return true;
            }
        }
        false
    }
}
