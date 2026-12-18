use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Instant;
use rayon::prelude::*;
use rusqlite::params;
use walkdir::WalkDir;
use crate::app_state::AppState;
use crate::media::{
    extract_full_media_metadata, geocode, is_supported_media, is_video_path,
    resolve_shortcut_target, thumbnail, video,
};

pub fn collect_media_files_with_shortcuts(root_dir: &str) -> Vec<PathBuf> {
    let mut file_list = Vec::new();
    let mut roots_to_scan = VecDeque::new();
    let mut scanned_roots = HashSet::new();

    roots_to_scan.push_back(PathBuf::from(root_dir));

    while let Some(current_root) = roots_to_scan.pop_front() {
        let canon = std::fs::canonicalize(&current_root)
            .unwrap_or_else(|_| current_root.clone())
            .to_string_lossy()
            .to_lowercase();
        if !scanned_roots.insert(canon) {
            continue;
        }

        for entry in WalkDir::new(&current_root)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                if e.file_type().is_dir() {
                    if let Some(name) = e.file_name().to_str() {
                        if name.starts_with('.') {
                            return false;
                        }
                    }
                }
                true
            })
            .filter_map(Result::ok)
        {
            let p = entry.path();
            if p.is_file() {
                let (is_img, is_vid) = is_supported_media(p);
                if is_img || is_vid {
                    file_list.push(p.to_path_buf());
                } else if p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("lnk"))
                    .unwrap_or(false)
                {
                    if let Some(target) = resolve_shortcut_target(p) {
                        if target.is_dir() {
                            roots_to_scan.push_back(target);
                        }
                    }
                }
            }
        }
    }

    // Prioritize images before videos matching Python scan_directory
    file_list.sort_by_key(|p| if is_video_path(p) { 1u8 } else { 0u8 });
    file_list
}

fn normalize_path_key(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

pub fn run_scan(folder: String, state: AppState) {
    let start_time = Instant::now();
    tracing::info!("Starting phased scan of: {}", folder);
    state.begin_scan("Scanning directories", 0);

    let folder_path = Path::new(&folder);
    if !folder_path.exists() {
        tracing::error!("Target folder does not exist: {}", folder);
        state.set_scan_idle("error");
        return;
    }

    let file_list = collect_media_files_with_shortcuts(&folder);
    tracing::info!("Found {} media files to check.", file_list.len());

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("Failed to get DB connection: {}", e);
            state.set_scan_idle("error");
            return;
        }
    };

    let existing_keys: HashSet<String> = {
        let mut stmt = conn.prepare("SELECT path FROM photos").unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .filter_map(Result::ok)
            .map(|s| normalize_path_key(&s))
            .collect()
    };

    let new_files: Vec<PathBuf> = file_list
        .into_iter()
        .filter(|p| !existing_keys.contains(&normalize_path_key(&p.to_string_lossy())))
        .collect();

    // Phase 1/3: Rapid Parallel Metadata Discovery
    if !new_files.is_empty() {
        let total_new = new_files.len();
        state.update_scan_progress(Some("Phase 1/3: Rapid Metadata Discovery"), Some(0), Some(total_new), None);

        let processed_counter = std::sync::atomic::AtomicUsize::new(0);
        let thumbs_dir = state.config.thumbnails_dir.clone();
        let ffmpeg_bin = state.config.ffmpeg_bin.clone();
        let ffprobe_bin = state.config.ffprobe_bin.clone();

        // Process in chunks of 32 so cancellation is responsive and DB commits batch cleanly
        for chunk in new_files.chunks(32) {
            if state.is_cancel_requested() {
                break;
            }
            let metas: Vec<(PathBuf, crate::media::FullMediaMetadata)> = chunk
                .par_iter()
                .map(|p| {
                    let meta = extract_full_media_metadata(p, &thumbs_dir, &ffmpeg_bin, &ffprobe_bin);
                    let cur = processed_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    state.update_scan_progress(None, Some(cur), None, Some(fname));
                    (p.clone(), meta)
                })
                .collect();

            if let Ok(mut stmt) = conn.prepare(
                "INSERT OR REPLACE INTO photos
                 (path, filename, date_taken, width, height, size, file_type, latitude, longitude, place_name, hash, trashed_at, archived_at, camera_make, camera_model, f_stop, exposure_time, focal_length, iso, duration, fps, video_codec)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
            ) {
                let now_iso = chrono::Local::now().to_rfc3339();
                for (path, meta) in metas {
                    let p_str = path.to_string_lossy().to_string();
                    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    let lower_p = p_str.to_lowercase();
                    let archived_time: Option<&str> = if lower_p.contains("screenshot")
                        || lower_p.contains("screen shot")
                        || lower_p.contains("screen_shot")
                    {
                        Some(&now_iso)
                    } else {
                        None
                    };
                    let _ = stmt.execute(params![
                        p_str,
                        fname,
                        meta.date_taken,
                        meta.width,
                        meta.height,
                        meta.size,
                        meta.file_type,
                        meta.latitude,
                        meta.longitude,
                        meta.hash,
                        archived_time,
                        meta.camera_make,
                        meta.camera_model,
                        meta.f_stop,
                        meta.exposure_time,
                        meta.focal_length,
                        meta.iso,
                        meta.duration,
                        meta.fps,
                        meta.video_codec,
                    ]);
                }
            }
        }
    }

    if state.is_cancel_requested() {
        state.set_scan_idle("");
        return;
    }

    // Phase 2/3: Missing Thumbnails & Reverse Geocoding
    let indexed: Vec<(String, Option<f64>, Option<f64>, Option<String>)> = {
        let mut stmt = conn
            .prepare("SELECT path, latitude, longitude, place_name FROM photos WHERE trashed_at IS NULL")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    };

    let thumb_todo: Vec<String> = indexed
        .iter()
        .filter(|(p, _, _, _)| {
            let tp = thumbnail::get_thumbnail_path(p, &state.config.thumbnails_dir);
            !tp.exists() && Path::new(p).exists()
        })
        .map(|(p, _, _, _)| p.clone())
        .collect();

    let geocode_todo: Vec<(String, f64, f64)> = indexed
        .iter()
        .filter_map(|(p, lat, lon, place)| match (lat, lon, place) {
            (Some(la), Some(lo), None) => Some((p.clone(), *la, *lo)),
            _ => None,
        })
        .collect();

    let phase2_total = thumb_todo.len() + geocode_todo.len();
    if phase2_total > 0 {
        state.update_scan_progress(Some("Phase 2/3: Thumbnail & Location Processing"), Some(0), Some(phase2_total), None);
        let processed_counter = std::sync::atomic::AtomicUsize::new(0);

        for chunk in thumb_todo.chunks(32) {
            if state.is_cancel_requested() {
                break;
            }
            chunk.par_iter().for_each(|p| {
                let pb = Path::new(p);
                let tp = thumbnail::get_thumbnail_path(p, &state.config.thumbnails_dir);
                if is_video_path(pb) {
                    let _ = video::extract_video_frame(pb, &tp, &state.config.ffmpeg_bin);
                } else {
                    let _ = thumbnail::generate_image_thumbnail(pb, &tp, &state.config.ffmpeg_bin);
                }
                let cur = processed_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
                state.update_scan_progress(None, Some(cur), None, Some(&format!("Thumbnail: {}", fname)));
            });
        }

        for (p, lat, lon) in geocode_todo {
            if state.is_cancel_requested() {
                break;
            }
            let cur = processed_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let fname = Path::new(&p).file_name().and_then(|n| n.to_str()).unwrap_or("");
            state.update_scan_progress(None, Some(cur), None, Some(&format!("Geocoding: {}", fname)));

            if let Some(place_name) = geocode::reverse_geocode(&conn, &state, lat, lon) {
                let _ = conn.execute(
                    "UPDATE photos SET place_name = ? WHERE path = ?",
                    params![place_name, p],
                );
            }
        }
    }

    let _ = geocode::update_smart_location_tags(&conn);

    // Phase 3/3: Missing perceptual hashes + AI face extraction & clustering
    let unhashed: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT path FROM photos WHERE (hash IS NULL OR hash = '') AND trashed_at IS NULL")
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    };

    if !unhashed.is_empty() && !state.is_cancel_requested() {
        let total_uh = unhashed.len();
        state.update_scan_progress(Some("Phase 3/3: Computing Missing Perceptual Hashes"), Some(0), Some(total_uh), None);
        for (i, p) in unhashed.iter().enumerate() {
            if state.is_cancel_requested() {
                break;
            }
            let pb = Path::new(p);
            if pb.exists() {
                let meta = extract_full_media_metadata(
                    pb,
                    &state.config.thumbnails_dir,
                    &state.config.ffmpeg_bin,
                    &state.config.ffprobe_bin,
                );
                if !meta.hash.is_empty() {
                    let _ = conn.execute("UPDATE photos SET hash = ? WHERE path = ?", params![meta.hash, p]);
                }
            }
            if i % 10 == 0 || i + 1 == total_uh {
                let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
                state.update_scan_progress(None, Some(i + 1), None, Some(fname));
            }
        }
    }

    if !new_files.is_empty() && !state.is_cancel_requested() {
        let total_faces_todo = new_files.len();
        state.update_scan_progress(
            Some("Phase 3/3: AI Face Detection & Clustering"),
            Some(0),
            Some(total_faces_todo),
            None,
        );
        let mut total_new_faces = 0usize;
        for (i, pb) in new_files.iter().enumerate() {
            if state.is_cancel_requested() {
                break;
            }
            if pb.exists() {
                total_new_faces += crate::ai::detect_faces_on_photo_dedup(&conn, &state, pb, 0.8);
            }
            if i % 5 == 0 || i + 1 == total_faces_todo {
                let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
                state.update_scan_progress(None, Some(i + 1), None, Some(fname));
            }
        }
        if total_new_faces > 0 && !state.is_cancel_requested() {
            state.update_scan_progress(
                Some("Phase 3/3: Clustering Detected Faces"),
                Some(total_faces_todo),
                Some(total_faces_todo),
                None,
            );
            crate::ai::run_incremental_clustering(&conn);
        }
    }

    state.clear_api_cache();
    state.set_scan_idle("");
    tracing::info!("Scan completed in {:.2?}", start_time.elapsed());
}
