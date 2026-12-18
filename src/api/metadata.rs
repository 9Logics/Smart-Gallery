use std::path::Path;
use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use crate::app_state::AppState;
use crate::db::queries;
use crate::media::{extract_full_media_metadata, geocode, thumbnail};

#[derive(Deserialize)]
pub struct PathsOrPhotosPayload {
    pub paths: Option<Vec<String>>,
    pub photos: Option<Vec<String>>,
}

impl PathsOrPhotosPayload {
    pub fn into_paths(self) -> Vec<String> {
        self.paths.or(self.photos).unwrap_or_default()
    }
}

pub fn move_file_cross_device(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::rename(src, dst) {
        Ok(_) => Ok(()),
        Err(_) => {
            std::fs::copy(src, dst)?;
            std::fs::remove_file(src)?;
            Ok(())
        }
    }
}

pub fn send_file_to_trash(path_str: &str, trash_dir: &Path) -> Result<(), String> {
    let src = Path::new(path_str);
    if !src.exists() {
        return Err("File does not exist on disk".to_string());
    }
    let _ = std::fs::create_dir_all(trash_dir);
    let file_hash = thumbnail::md5_hex(path_str.as_bytes());
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();
    let dst = trash_dir.join(format!("{}{}", file_hash, ext));
    move_file_cross_device(src, &dst).map_err(|e| e.to_string())
}

pub async fn archive_move(
    State(state): State<AppState>,
    Json(payload): Json<PathsOrPhotosPayload>,
) -> impl IntoResponse {
    let paths = payload.into_paths();
    if paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "No paths provided" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let now = chrono::Local::now().to_rfc3339();
    let mut count = 0usize;
    for p in &paths {
        if let Ok(rows) = conn.execute(
            "UPDATE photos SET archived_at = ? WHERE path = ?",
            params![now, p],
        ) {
            if rows > 0 {
                count += 1;
            }
        }
    }

    if count == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "Failed to archive: paths not found in database" })),
        )
            .into_response();
    }

    state.clear_api_cache();
    Json(serde_json::json!({ "status": "success", "count": count })).into_response()
}

pub async fn archive_restore(
    State(state): State<AppState>,
    Json(payload): Json<PathsOrPhotosPayload>,
) -> impl IntoResponse {
    let paths = payload.into_paths();
    if paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "No paths provided" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut count = 0usize;
    for p in &paths {
        if let Ok(rows) = conn.execute("UPDATE photos SET archived_at = NULL WHERE path = ?", params![p]) {
            if rows > 0 {
                count += 1;
            }
        }
    }

    if count == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "Failed to unarchive: paths not found in database" })),
        )
            .into_response();
    }

    state.clear_api_cache();
    Json(serde_json::json!({ "status": "success", "count": count })).into_response()
}

pub async fn move_to_trash(
    State(state): State<AppState>,
    Json(payload): Json<PathsOrPhotosPayload>,
) -> impl IntoResponse {
    let paths = payload.into_paths();
    if paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "No paths provided" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let now = chrono::Local::now().to_rfc3339();
    let mut success_count = 0usize;
    let mut errors = Vec::new();

    for p in &paths {
        match send_file_to_trash(p, &state.config.trash_dir) {
            Ok(_) => {
                if let Ok(rows) = conn.execute(
                    "UPDATE photos SET trashed_at = ? WHERE path = ?",
                    params![now, p],
                ) {
                    if rows > 0 {
                        success_count += 1;
                    } else {
                        errors.push(format!("{}: Database row not found", p));
                    }
                }
            }
            Err(e) => errors.push(format!("{}: {}", p, e)),
        }
    }

    state.clear_api_cache();
    if !errors.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "status": "error",
                "message": format!("Failed to trash some items: {}", errors.join(", "))
            })),
        )
            .into_response();
    }

    Json(serde_json::json!({ "status": "success", "count": success_count })).into_response()
}

pub async fn restore_from_trash(
    State(state): State<AppState>,
    Json(payload): Json<PathsOrPhotosPayload>,
) -> impl IntoResponse {
    let paths = payload.into_paths();
    if paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "No paths provided" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut success_count = 0usize;
    let mut errors = Vec::new();

    for p in &paths {
        let src_path = Path::new(p);
        let file_hash = thumbnail::md5_hex(p.as_bytes());
        let ext = src_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e))
            .unwrap_or_default();
        let trash_file = state.config.trash_dir.join(format!("{}{}", file_hash, ext));

        if trash_file.exists() {
            match move_file_cross_device(&trash_file, src_path) {
                Ok(_) => {
                    if let Ok(rows) =
                        conn.execute("UPDATE photos SET trashed_at = NULL WHERE path = ?", params![p])
                    {
                        if rows > 0 {
                            success_count += 1;
                        } else {
                            errors.push(format!("{}: Database row not found", p));
                        }
                    }
                }
                Err(e) => errors.push(format!("{}: {}", p, e)),
            }
        } else {
            errors.push(format!("{}: File not found in trash directory", p));
        }
    }

    state.clear_api_cache();
    if !errors.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "status": "error",
                "message": format!("Failed to restore some items: {}", errors.join(", "))
            })),
        )
            .into_response();
    }

    Json(serde_json::json!({ "status": "success", "count": success_count })).into_response()
}

pub async fn empty_trash() -> impl IntoResponse {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({
            "status": "error",
            "message": "Empty trash is disabled. Delete items individually."
        })),
    )
}

pub async fn purge_trash(
    State(state): State<AppState>,
    Json(payload): Json<PathsOrPhotosPayload>,
) -> impl IntoResponse {
    let paths = payload.into_paths();
    if paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "status": "error", "message": "No paths provided" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut success_count = 0usize;
    for p in &paths {
        let src = Path::new(p);
        let file_hash = thumbnail::md5_hex(p.as_bytes());
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e))
            .unwrap_or_default();
        let trash_file = state.config.trash_dir.join(format!("{}{}", file_hash, ext));

        if trash_file.exists() {
            let _ = trash::delete(&trash_file);
        } else if src.exists() {
            let _ = trash::delete(src);
        }

        if queries::completely_delete_photo_data(
            &conn,
            p,
            &state.config.thumbnails_dir,
            &state.config.faces_dir,
        )
        .is_ok()
        {
            success_count += 1;
        }
    }

    state.clear_api_cache();
    Json(serde_json::json!({ "status": "success", "count": success_count })).into_response()
}

pub async fn metadata_rescan(State(state): State<AppState>) -> impl IntoResponse {
    state.queue_scan("metadata_rescan", |st| {
        st.begin_scan("Refreshing EXIF & Dates", 0);
        let Ok(conn) = st.db_pool.get() else {
            st.set_scan_idle("");
            return;
        };

        let all_paths: Vec<String> = match conn.prepare("SELECT path FROM photos") {
            Ok(mut stmt) => stmt
                .query_map([], |r| r.get::<_, String>(0))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect(),
            Err(_) => Vec::new(),
        };

        st.update_scan_progress(None, Some(0), Some(all_paths.len()), None);
        for (i, p) in all_paths.iter().enumerate() {
            if st.is_cancel_requested() {
                break;
            }
            let pb = Path::new(p);
            if pb.exists() {
                let meta = extract_full_media_metadata(
                    pb,
                    &st.config.thumbnails_dir,
                    &st.config.ffmpeg_bin,
                    &st.config.ffprobe_bin,
                );
                let _ = conn.execute(
                    "UPDATE photos SET
                        date_taken = ?, width = ?, height = ?, size = ?, file_type = ?,
                        latitude = ?, longitude = ?, camera_make = ?, camera_model = ?,
                        f_stop = ?, exposure_time = ?, focal_length = ?, iso = ?,
                        duration = ?, fps = ?, video_codec = ?
                     WHERE path = ?",
                    params![
                        meta.date_taken,
                        meta.width,
                        meta.height,
                        meta.size,
                        meta.file_type,
                        meta.latitude,
                        meta.longitude,
                        meta.camera_make,
                        meta.camera_model,
                        meta.f_stop,
                        meta.exposure_time,
                        meta.focal_length,
                        meta.iso,
                        meta.duration,
                        meta.fps,
                        meta.video_codec,
                        p
                    ],
                );
            }
            let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
            st.update_scan_progress(None, Some(i + 1), None, Some(fname));
        }
        st.set_scan_idle("");
    });

    Json(serde_json::json!({ "status": "started" }))
}

pub async fn refresh_places(State(state): State<AppState>) -> impl IntoResponse {
    state.queue_scan("refresh_places", |st| {
        st.begin_scan("Refreshing Places Geocoding", 0);
        let Ok(conn) = st.db_pool.get() else {
            st.set_scan_idle("");
            return;
        };

        let _ = conn.execute("DELETE FROM geocoding_cache", []);
        let rows: Vec<(String, f64, f64)> = match conn.prepare(
            "SELECT path, latitude, longitude FROM photos WHERE latitude IS NOT NULL AND longitude IS NOT NULL",
        ) {
            Ok(mut stmt) => stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect(),
            Err(_) => Vec::new(),
        };

        st.update_scan_progress(None, Some(0), Some(rows.len()), None);
        for (i, (p, lat, lon)) in rows.iter().enumerate() {
            if st.is_cancel_requested() {
                break;
            }
            if let Some(place) = geocode::reverse_geocode(&conn, &st, *lat, *lon) {
                let _ = conn.execute(
                    "UPDATE photos SET place_name = ? WHERE path = ?",
                    params![place, p],
                );
            }
            let fname = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("");
            st.update_scan_progress(None, Some(i + 1), None, Some(fname));
        }
        st.set_scan_idle("");
    });

    Json(serde_json::json!({ "success": true, "message": "Places refresh started" }))
}
