use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use regex::Regex;
use rusqlite::params;
use serde::Deserialize;
use crate::api::metadata::send_file_to_trash;
use crate::app_state::AppState;
use crate::media::{is_video_path, thumbnail};

fn re_copy_suffix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(\s*\(\d+\)|\s*-\s*Copy(\s*\(\d+\))?)+$").unwrap())
}

pub fn analyze_filename(filename: &str) -> (String, bool) {
    let path = Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(filename);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();

    if re_copy_suffix().is_match(stem) {
        let clean_stem = re_copy_suffix().replace(stem, "").to_string();
        return (format!("{}{}", clean_stem, ext), true);
    }
    (filename.to_string(), false)
}

#[derive(Clone)]
struct DupPhotoRow {
    path: String,
    filename: String,
    date_taken: Option<String>,
    width: i64,
    height: i64,
    size: i64,
    file_type: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    place_name: Option<String>,
}

impl DupPhotoRow {
    fn metadata_score(&self) -> i32 {
        let mut s = 0;
        if self.date_taken.is_some() {
            s += 1;
        }
        if self.latitude.is_some() && self.longitude.is_some() {
            s += 2;
        }
        if self.place_name.is_some() {
            s += 1;
        }
        s
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "filename": self.filename,
            "date_taken": self.date_taken,
            "width": self.width,
            "height": self.height,
            "size": self.size,
            "file_type": self.file_type,
            "latitude": self.latitude,
            "longitude": self.longitude,
            "place_name": self.place_name,
        })
    }
}

pub async fn get_duplicates(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let dup_hashes: Vec<String> = match conn.prepare(
        "SELECT hash FROM photos
         WHERE hash IS NOT NULL AND hash != '' AND trashed_at IS NULL
         GROUP BY hash
         HAVING COUNT(*) > 1",
    ) {
        Ok(mut stmt) => stmt
            .query_map([], |r| r.get::<_, String>(0))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let mut duplicates = Vec::new();
    let Ok(mut row_stmt) = conn.prepare(
        "SELECT path, filename, date_taken, COALESCE(width, 0), COALESCE(height, 0), COALESCE(size, 0), file_type, latitude, longitude, place_name
         FROM photos
         WHERE hash = ? AND trashed_at IS NULL",
    ) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    for h in dup_hashes {
        let rows: Vec<DupPhotoRow> = row_stmt
            .query_map([&h], |r| {
                Ok(DupPhotoRow {
                    path: r.get(0)?,
                    filename: r.get(1)?,
                    date_taken: r.get(2)?,
                    width: r.get(3)?,
                    height: r.get(4)?,
                    size: r.get(5)?,
                    file_type: r.get(6)?,
                    latitude: r.get(7)?,
                    longitude: r.get(8)?,
                    place_name: r.get(9)?,
                })
            })
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect();

        let mut clusters: Vec<Vec<DupPhotoRow>> = Vec::new();
        for r in rows {
            let is_vid = is_video_path(Path::new(&r.path));
            let mut placed = false;
            for cluster in &mut clusters {
                let rep = &cluster[0];
                let rep_vid = is_video_path(Path::new(&rep.path));
                if is_vid != rep_vid {
                    continue;
                }
                let max_s = r.size.max(rep.size) as f64;
                let min_s = r.size.min(rep.size).max(1) as f64;
                let ratio = max_s / min_s;
                let abs_diff = (r.size - rep.size).abs();
                if ratio <= 2.0 || abs_diff <= 102_400 {
                    cluster.push(r.clone());
                    placed = true;
                    break;
                }
            }
            if !placed {
                clusters.push(vec![r]);
            }
        }

        for (cluster_idx, cluster) in clusters.into_iter().filter(|c| c.len() > 1).enumerate() {
            let mut analyzed: Vec<(DupPhotoRow, String, bool, i32)> = cluster
                .into_iter()
                .map(|r| {
                    let (clean, is_copy) = analyze_filename(&r.filename);
                    let score = r.metadata_score();
                    (r, clean, is_copy, score)
                })
                .collect();

            analyzed.sort_by(|a, b| {
                let key_a = (
                    a.3,
                    if a.2 { -1 } else { 1 },
                    a.0.size,
                    a.0.width * a.0.height,
                );
                let key_b = (
                    b.3,
                    if b.2 { -1 } else { 1 },
                    b.0.size,
                    b.0.width * b.0.height,
                );
                key_b.cmp(&key_a)
            });

            let keep_item = &analyzed[0];
            let delete_items = &analyzed[1..];

            let mut action = "KEEP_AS_IS";
            let reason;
            if keep_item.2 {
                if delete_items.iter().any(|x| !x.2) {
                    action = "KEEP_AND_RENAME";
                    reason = "Kept copy due to better metadata; duplicate suffix will be removed.";
                } else {
                    reason = "Kept copy as original (only copies exist).";
                }
            } else if delete_items.iter().any(|x| x.2) {
                reason = "Kept original; suggested deleting copies.";
            } else {
                reason = "Kept highest quality original.";
            }

            duplicates.push(serde_json::json!({
                "hash": format!("{}_{}", h, cluster_idx),
                "keep": keep_item.0.to_json(),
                "delete": delete_items.iter().map(|x| x.0.to_json()).collect::<Vec<_>>(),
                "action": action,
                "reason": reason
            }));
        }
    }

    Json(duplicates).into_response()
}

#[derive(Deserialize)]
pub struct ResolutionItem {
    pub delete_path: Option<String>,
    pub keep_path: Option<String>,
    pub action: Option<String>,
}

#[derive(Deserialize)]
pub struct ResolveDuplicatesPayload {
    #[serde(default)]
    pub resolutions: Vec<ResolutionItem>,
}

pub async fn resolve_duplicates(
    State(state): State<AppState>,
    Json(payload): Json<ResolveDuplicatesPayload>,
) -> impl IntoResponse {
    if payload.resolutions.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "No resolutions provided" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let mut deleted_paths = HashSet::new();
    let mut renamed_count = 0usize;
    let mut trash_errors = Vec::new();
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    for res in &payload.resolutions {
        if let Some(ref del_path) = res.delete_path {
            if Path::new(del_path).exists() {
                match send_file_to_trash(del_path, &state.config.trash_dir) {
                    Ok(_) => {
                        let _ = conn.execute(
                            "UPDATE photos SET trashed_at = ? WHERE path = ?",
                            params![now, del_path],
                        );
                        deleted_paths.insert(del_path.clone());
                    }
                    Err(e) => trash_errors.push(format!("{}: {}", del_path, e)),
                }
            }
        }
    }

    for res in &payload.resolutions {
        if res.action.as_deref() == Some("KEEP_AND_RENAME") {
            if let Some(ref keep_path) = res.keep_path {
                let keep_pb = Path::new(keep_path);
                if keep_pb.exists() {
                    let filename = keep_pb
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    let (clean_name, _) = analyze_filename(filename);
                    let parent = keep_pb.parent().unwrap_or(Path::new("."));
                    let new_pb = parent.join(&clean_name);
                    let new_path = new_pb.to_string_lossy().to_string();

                    if !new_pb.exists() || deleted_paths.contains(&new_path) {
                        if std::fs::rename(keep_pb, &new_pb).is_ok() {
                            renamed_count += 1;
                            let old_thumb = thumbnail::get_thumbnail_path(keep_path, &state.config.thumbnails_dir);
                            let new_thumb = thumbnail::get_thumbnail_path(&new_path, &state.config.thumbnails_dir);
                            if old_thumb.exists() {
                                if new_thumb.exists() {
                                    let _ = std::fs::remove_file(&new_thumb);
                                }
                                let _ = std::fs::rename(&old_thumb, &new_thumb);
                            }

                            let _ = conn.execute_batch("PRAGMA foreign_keys = OFF;");
                            let _ = conn.execute(
                                "UPDATE faces SET photo_path = ? WHERE photo_path = ?",
                                params![new_path, keep_path],
                            );
                            let _ = conn.execute(
                                "UPDATE album_photos SET photo_path = ? WHERE photo_path = ?",
                                params![new_path, keep_path],
                            );
                            let _ = conn.execute(
                                "UPDATE photo_embeddings SET photo_path = ? WHERE photo_path = ?",
                                params![new_path, keep_path],
                            );
                            let _ = conn.execute(
                                "UPDATE photos_fts SET path = ? WHERE path = ?",
                                params![new_path, keep_path],
                            );
                            let _ = conn.execute(
                                "UPDATE photos SET path = ?, filename = ? WHERE path = ?",
                                params![new_path, clean_name, keep_path],
                            );
                            let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
                        }
                    }
                }
            }
        }
    }

    state.clear_api_cache();
    Json(serde_json::json!({
        "success": true,
        "deleted": deleted_paths.len(),
        "renamed": renamed_count,
        "errors": trash_errors
    }))
    .into_response()
}
