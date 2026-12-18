use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub port: u16,
    pub base_dir: PathBuf,
    pub static_dir: PathBuf,
    pub templates_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub db_path: PathBuf,
    pub thumbnails_dir: PathBuf,
    pub faces_dir: PathBuf,
    pub trash_dir: PathBuf,
    pub hero_cache_path: PathBuf,
    pub hero_overrides_path: PathBuf,
    pub window_state_path: PathBuf,
    pub webview_data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub ffmpeg_bin: PathBuf,
    pub ffprobe_bin: PathBuf,
}

impl AppConfig {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        // Prefer directory containing `ui/templates/index.html` (handles launching from shortcut or cargo run)
        let base_dir = if let Some(ref ed) = exe_dir {
            if ed.join("ui").join("templates").join("index.html").exists() {
                ed.clone()
            } else {
                cwd
            }
        } else {
            cwd
        };

        let static_dir = base_dir.join("ui").join("static");
        let templates_dir = base_dir.join("ui").join("templates");
        let assets_dir = base_dir.join("assets");
        let models_dir = assets_dir.join("models");
        let ffmpeg_bin = assets_dir.join("bin").join("ffmpeg.exe");
        let ffprobe_bin = assets_dir.join("bin").join("ffprobe.exe");

        // Determine cache directory:
        // 1. Environment variable GALLERY_CACHE_DIR
        // 2. Sibling directory "../Project Gallery One/.cache" if its gallery.db exists (shared seamless transition)
        // 3. Local ".cache"
        let cache_dir = if let Ok(val) = std::env::var("GALLERY_CACHE_DIR") {
            let p = PathBuf::from(val);
            tracing::info!("Using custom GALLERY_CACHE_DIR: {:?}", p);
            p
        } else {
            let shared_candidate = base_dir
                .parent()
                .map(|p| p.join("Project Gallery One").join(".cache"));
            let local_db = base_dir.join(".cache").join("gallery.db");

            if local_db.exists() {
                // Check if local DB has photos, or if sibling shared DB has significantly more
                let shared_has_db = shared_candidate
                    .as_ref()
                    .map(|s| s.join("gallery.db").exists())
                    .unwrap_or(false);
                if shared_has_db {
                    let local_size = std::fs::metadata(&local_db).map(|m| m.len()).unwrap_or(0);
                    let shared_size = shared_candidate
                        .as_ref()
                        .and_then(|s| std::fs::metadata(s.join("gallery.db")).ok())
                        .map(|m| m.len())
                        .unwrap_or(0);
                    if shared_size > local_size + 1024 * 1024 {
                        let shared = shared_candidate.unwrap();
                        tracing::info!("Using existing populated shared DB & cache at: {:?}", shared);
                        shared
                    } else {
                        base_dir.join(".cache")
                    }
                } else {
                    base_dir.join(".cache")
                }
            } else if let Some(ref shared) = shared_candidate {
                if shared.join("gallery.db").exists() {
                    tracing::info!("Using existing shared database & cache at: {:?}", shared);
                    shared.clone()
                } else {
                    base_dir.join(".cache")
                }
            } else {
                base_dir.join(".cache")
            }
        };

        let thumbnails_dir = cache_dir.join("thumbnails");
        let faces_dir = cache_dir.join("faces");
        let trash_dir = cache_dir.join("trash");
        let db_path = cache_dir.join("gallery.db");
        let hero_cache_path = cache_dir.join("hero_cache.json");
        let hero_overrides_path = cache_dir.join("hero_overrides.json");
        let window_state_path = cache_dir.join("window_state.json");
        let webview_data_dir = cache_dir.join("webview_data_rust");

        let _ = std::fs::create_dir_all(&cache_dir);
        let _ = std::fs::create_dir_all(&thumbnails_dir);
        let _ = std::fs::create_dir_all(&faces_dir);
        let _ = std::fs::create_dir_all(&trash_dir);
        let _ = std::fs::create_dir_all(&webview_data_dir);

        Self {
            port: 5000,
            base_dir,
            static_dir,
            templates_dir,
            cache_dir,
            db_path,
            thumbnails_dir,
            faces_dir,
            trash_dir,
            hero_cache_path,
            hero_overrides_path,
            window_state_path,
            webview_data_dir,
            models_dir,
            ffmpeg_bin,
            ffprobe_bin,
        }
    }

    pub fn resolve_model_path(&self, rel: &str) -> Option<PathBuf> {
        let p1 = self.models_dir.join(rel);
        if p1.exists() {
            return Some(p1);
        }
        let p2 = self.cache_dir.join("models").join(rel);
        if p2.exists() {
            return Some(p2);
        }
        None
    }

    pub fn is_path_in_dir(root: &Path, target: &Path) -> bool {
        let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let target_canon = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
        let r_str = root_canon.to_string_lossy().to_lowercase();
        let t_str = target_canon.to_string_lossy().to_lowercase();
        if t_str == r_str {
            return true;
        }
        target_canon.starts_with(&root_canon)
            || t_str.starts_with(&(r_str.trim_end_matches('\\').to_string() + "\\"))
    }
}
