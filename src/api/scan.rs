use std::collections::HashMap;
use std::path::Path;
use axum::{
    extract::State,
    response::IntoResponse,
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use crate::app_state::AppState;
use crate::db::queries;
use crate::media::scanner::collect_media_files_with_shortcuts;

#[derive(Deserialize)]
pub struct ScanDirectoryPayload {
    pub folder: Option<String>,
}

pub async fn start_scan(
    State(state): State<AppState>,
    payload: Option<Json<ScanDirectoryPayload>>,
) -> impl IntoResponse {
    let folder_opt = payload.and_then(|p| p.0.folder);
    let folder = if let Some(f) = folder_opt.filter(|s| !s.trim().is_empty()) {
        f
    } else {
        let conn = match state.db_pool.get() {
            Ok(c) => c,
            Err(_) => return Json(serde_json::json!({ "error": "DB pool error" })).into_response(),
        };
        match queries::get_setting(&conn, "scan_folder") {
            Ok(Some(f)) if !f.trim().is_empty() => f,
            _ => {
                return (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "No directory set" })),
                )
                    .into_response()
            }
        }
    };

    let folder_clone = folder.clone();
    let added = state.queue_scan("full_scan", move |st| {
        crate::media::scanner::run_scan(folder_clone, st);
    });

    if !added {
        Json(serde_json::json!({
            "success": true,
            "message": "Full scan is already queued or running"
        }))
        .into_response()
    } else {
        Json(serde_json::json!({
            "success": true,
            "message": "Directory scan queued"
        }))
        .into_response()
    }
}

pub async fn get_scan_status(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.scan_status_snapshot()).into_response()
}

pub async fn cancel_scan(State(state): State<AppState>) -> impl IntoResponse {
    let cancelled = state.cancel_scans();
    if cancelled {
        Json(serde_json::json!({ "success": true })).into_response()
    } else {
        Json(serde_json::json!({
            "success": false,
            "message": "No active scan to cancel"
        }))
        .into_response()
    }
}

fn relink_missing_files_internal(st: &AppState, conn: &rusqlite::Connection, root_dir: Option<&str>) {
    let photos: Vec<(String, String, i64)> = conn
        .prepare("SELECT path, filename, COALESCE(size, 0) FROM photos")
        .ok()
        .map(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default();

    let missing: Vec<(String, String, i64)> = photos
        .into_iter()
        .filter(|(p, _, _)| !Path::new(p).exists())
        .collect();

    if let (Some(root), false) = (root_dir, missing.is_empty()) {
        st.update_scan_progress(None, Some(0), Some(missing.len()), None);
        let available_files: HashMap<(String, i64), String> = collect_media_files_with_shortcuts(root)
            .into_iter()
            .filter_map(|pb| {
                let fname = pb.file_name()?.to_str()?.to_string();
                let sz = std::fs::metadata(&pb).ok()?.len() as i64;
                Some(((fname, sz), pb.to_string_lossy().to_string()))
            })
            .collect();

        for (i, (old_path, fname, fsize)) in missing.iter().enumerate() {
            if st.is_cancel_requested() {
                break;
            }
            st.update_scan_progress(None, Some(i + 1), None, Some(fname));

            if let Some(new_path) = available_files.get(&(fname.clone(), *fsize)) {
                let exists_new = conn
                    .query_row("SELECT 1 FROM photos WHERE path = ?", [new_path], |r| r.get::<_, i64>(0))
                    .is_ok();
                if exists_new {
                    let _ = conn.execute(
                        "UPDATE OR IGNORE faces SET photo_path = ? WHERE photo_path = ?",
                        params![new_path, old_path],
                    );
                    let _ = conn.execute(
                        "UPDATE OR IGNORE album_photos SET photo_path = ? WHERE photo_path = ?",
                        params![new_path, old_path],
                    );
                    let _ = queries::completely_delete_photo_data(
                        conn,
                        old_path,
                        &st.config.thumbnails_dir,
                        &st.config.faces_dir,
                    );
                } else {
                    let _ = conn.execute_batch("PRAGMA foreign_keys = OFF;");
                    let _ = conn.execute("UPDATE photos SET path = ? WHERE path = ?", params![new_path, old_path]);
                    let _ = conn.execute("UPDATE faces SET photo_path = ? WHERE photo_path = ?", params![new_path, old_path]);
                    let _ = conn.execute("UPDATE album_photos SET photo_path = ? WHERE photo_path = ?", params![new_path, old_path]);
                    let _ = conn.execute("UPDATE photo_embeddings SET photo_path = ? WHERE photo_path = ?", params![new_path, old_path]);
                    let _ = conn.execute("UPDATE photos_fts SET path = ? WHERE path = ?", params![new_path, old_path]);
                    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
                }
            } else {
                let _ = queries::completely_delete_photo_data(
                    conn,
                    old_path,
                    &st.config.thumbnails_dir,
                    &st.config.faces_dir,
                );
            }
        }
    }
}

pub async fn track_moved(State(state): State<AppState>) -> impl IntoResponse {
    let added = state.queue_scan("track_moved", |st| {
        st.begin_scan("Tracking moved/missing files", 0);
        if let Ok(conn) = st.db_pool.get() {
            let root = queries::get_setting(&conn, "scan_folder").ok().flatten();
            relink_missing_files_internal(&st, &conn, root.as_deref());
        }
        st.set_scan_idle("");
    });
    if !added {
        Json(serde_json::json!({ "status": "already_queued" }))
    } else {
        Json(serde_json::json!({ "status": "started" }))
    }
}

pub async fn rebuild_cache(State(state): State<AppState>) -> impl IntoResponse {
    state.queue_scan("cache_rebuild", |st| {
        st.begin_scan("Rebuilding Mapping & Cache", 0);
        if let Ok(conn) = st.db_pool.get() {
            let root = queries::get_setting(&conn, "scan_folder").ok().flatten();
            relink_missing_files_internal(&st, &conn, root.as_deref());
        }

        st.update_scan_progress(Some("Wiping Cache Directories"), None, None, None);
        for dir in [&st.config.thumbnails_dir, &st.config.faces_dir] {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.filter_map(Result::ok) {
                    let p = entry.path();
                    if p.is_dir() {
                        let _ = std::fs::remove_dir_all(&p);
                    } else {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
        }
        st.set_scan_idle("");
    });

    Json(serde_json::json!({ "success": true, "message": "Cache rebuild started" }))
}

pub async fn scan_hero_ai(State(state): State<AppState>) -> impl IntoResponse {
    let added = state.queue_scan("hero_ai", |st| {
        crate::ai::run_hero_ai_scan(&st);
    });
    if !added {
        Json(serde_json::json!({ "success": true, "message": "Hero AI scan already queued" }))
    } else {
        Json(serde_json::json!({ "success": true }))
    }
}

pub async fn scan_object_ai(State(state): State<AppState>) -> impl IntoResponse {
    let added = state.queue_scan("object_ai", |st| {
        crate::ai::run_object_ai_scan(&st);
    });
    if !added {
        Json(serde_json::json!({ "success": true, "message": "Object AI scan already queued" }))
    } else {
        Json(serde_json::json!({ "success": true, "message": "Object AI scan started" }))
    }
}
