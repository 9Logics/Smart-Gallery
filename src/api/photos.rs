use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use axum::{
    extract::{Path as AxumPath, Query, Request, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDateTime;
use image::imageops::FilterType;
use regex::Regex;
use rusqlite::params;
use serde::Deserialize;
use tower::ServiceExt;
use tower_http::services::ServeFile;
use walkdir::WalkDir;
use crate::ai;
use crate::app_state::AppState;
use crate::db::queries;
use crate::media::{
    exif, extract_full_media_metadata, geocode, is_video_path, thumbnail, video,
};

fn re_filename_date() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d{4})(\d{2})(\d{2})_(\d{2})(\d{2})(\d{2})").unwrap())
}

fn resolve_path_variants(raw: &str) -> PathBuf {
    let normalized = raw.replace('/', "\\");
    let pb = PathBuf::from(&normalized);
    if pb.exists() {
        pb
    } else {
        PathBuf::from(raw)
    }
}

fn resolve_db_photo_path(conn: &rusqlite::Connection, raw: &str) -> String {
    let back = raw.replace('/', "\\");
    if let Ok(p) = conn.query_row("SELECT path FROM photos WHERE path = ?", [&back], |r| {
        r.get::<_, String>(0)
    }) {
        return p;
    }
    if let Ok(p) = conn.query_row("SELECT path FROM photos WHERE path = ?", [raw], |r| {
        r.get::<_, String>(0)
    }) {
        return p;
    }
    back
}

pub async fn list_photos(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let conn = state.db_pool.get()?;
        let mut photos = queries::query_photos_map(&conn, &params)?;

        let search_q = params.get("search").map(|s| s.trim()).unwrap_or("");
        let smart_enabled = params
            .get("smart")
            .map(|s| s != "false" && s != "0")
            .unwrap_or(true);

        if !search_q.is_empty() && smart_enabled {
            let semantic_paths = ai::semantic_search(&conn, &state, search_q, 0.24, 50);
            if !semantic_paths.is_empty() {
                let existing: HashSet<String> = photos.iter().map(|p| p.path.clone()).collect();
                let new_semantic: Vec<String> = semantic_paths
                    .into_iter()
                    .filter(|p| !existing.contains(p))
                    .collect();

                if !new_semantic.is_empty() {
                    let mut filter_params = params.clone();
                    filter_params.remove("search");
                    if let Ok(filtered) = queries::query_photos_map(&conn, &filter_params) {
                        let mut by_path: HashMap<String, _> =
                            filtered.into_iter().map(|p| (p.path.clone(), p)).collect();
                        for path in new_semantic {
                            if let Some(mut photo) = by_path.remove(&path) {
                                photo.is_strict_match = Some(false);
                                photos.push(photo);
                            }
                        }
                    }
                }
            }
        }

        Ok(serde_json::json!(photos))
    })
    .await;

    match res {
        Ok(Ok(val)) => Json(val).into_response(),
        Ok(Err(e)) => {
            tracing::error!("query_photos_map error: {}", e);
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

pub async fn serve_photo_file(
    State(state): State<AppState>,
    AxumPath(photo_path): AxumPath<String>,
    req: Request,
) -> Response {
    let path = resolve_path_variants(&photo_path);
    if !state.is_path_authorized(&path) {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    if !path.exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if matches!(ext.as_str(), "heic" | "heif" | "tiff" | "tif") {
        let ffmpeg = state.config.ffmpeg_bin.clone();
        let path_clone = path.clone();
        let res = tokio::task::spawn_blocking(move || {
            let img = thumbnail::decode_image_with_orientation(&path_clone, &ffmpeg)?;
            thumbnail::encode_jpeg_bytes(&img, 85)
        })
        .await;

        if let Ok(Ok(jpeg_bytes)) = res {
            return ([(header::CONTENT_TYPE, "image/jpeg")], jpeg_bytes).into_response();
        }
        // Fallback to cached thumbnail
        let p_str = path.to_string_lossy().to_string();
        let tp = thumbnail::get_thumbnail_path(&p_str, &state.config.thumbnails_dir);
        if let Ok(bytes) = tokio::fs::read(&tp).await {
            return ([(header::CONTENT_TYPE, "image/webp")], bytes).into_response();
        }
        return (StatusCode::INTERNAL_SERVER_ERROR, "Failed to decode image").into_response();
    }

    // Stream video/image via tower-http ServeFile (supports HTTP 206 Partial Content Range requests)
    let (parts, _body) = req.into_parts();
    let empty_req = Request::from_parts(parts, axum::body::Body::empty());
    match ServeFile::new(&path).oneshot(empty_req).await {
        Ok(resp) => resp.into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Failed to serve file").into_response(),
    }
}

pub async fn serve_photo_thumbnail(
    State(state): State<AppState>,
    AxumPath(photo_path): AxumPath<String>,
) -> Response {
    let path = resolve_path_variants(&photo_path);
    if !state.is_path_authorized(&path) {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }

    let normalized = photo_path.replace('/', "\\");
    let mut thumb_path = thumbnail::get_thumbnail_path(&normalized, &state.config.thumbnails_dir);
    if !thumb_path.exists() {
        let alt = thumbnail::get_thumbnail_path(&photo_path, &state.config.thumbnails_dir);
        if alt.exists() {
            thumb_path = alt;
        }
    }

    if !thumb_path.exists() {
        if !path.exists() {
            return (StatusCode::NOT_FOUND, "Thumbnail and source missing").into_response();
        }
        let gen_target = thumbnail::get_thumbnail_path(
            &path.to_string_lossy(),
            &state.config.thumbnails_dir,
        );
        let p_clone = path.clone();
        let gen_clone = gen_target.clone();
        let ffmpeg = state.config.ffmpeg_bin.clone();
        let ok = tokio::task::spawn_blocking(move || {
            if is_video_path(&p_clone) {
                video::extract_video_frame(&p_clone, &gen_clone, &ffmpeg).is_ok()
            } else {
                thumbnail::generate_image_thumbnail(&p_clone, &gen_clone, &ffmpeg).is_ok()
            }
        })
        .await
        .unwrap_or(false);

        if ok && gen_target.exists() {
            thumb_path = gen_target;
        } else {
            return (StatusCode::INTERNAL_SERVER_ERROR, "Thumbnail generation failed").into_response();
        }
    }

    match tokio::fs::read(&thumb_path).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/webp")], bytes).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Thumbnail missing").into_response(),
    }
}

#[derive(Deserialize)]
pub struct FavoritePayload {
    pub path: String,
    pub favorite: Option<bool>,
}

pub async fn toggle_favorite(
    State(state): State<AppState>,
    Json(payload): Json<FavoritePayload>,
) -> impl IntoResponse {
    if payload.path.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing path" })),
        )
            .into_response();
    }
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::toggle_or_set_favorite(&conn, &payload.path, payload.favorite) {
        Ok(Some(is_fav)) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true, "is_favorite": is_fav })).into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Photo not found" })),
        )
            .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
pub struct RefreshIfChangedPayload {
    pub path: Option<String>,
    pub expected_size: Option<i64>,
}

pub async fn refresh_if_changed(
    State(state): State<AppState>,
    Json(payload): Json<RefreshIfChangedPayload>,
) -> impl IntoResponse {
    let Some(path_str) = payload.path else {
        return Json(serde_json::json!({ "changed": false, "error": "file missing" })).into_response();
    };
    let pb = PathBuf::from(&path_str);
    if !pb.exists() {
        return Json(serde_json::json!({ "changed": false, "error": "file missing" })).into_response();
    }

    let current_size = std::fs::metadata(&pb).map(|m| m.len() as i64).unwrap_or(0);
    if Some(current_size) == payload.expected_size {
        return Json(serde_json::json!({ "changed": false })).into_response();
    }

    let mut meta = extract_full_media_metadata(
        &pb,
        &state.config.thumbnails_dir,
        &state.config.ffmpeg_bin,
        &state.config.ffprobe_bin,
    );
    let old_thumb = thumbnail::get_thumbnail_path(&path_str, &state.config.thumbnails_dir);
    if old_thumb.exists() {
        let _ = std::fs::remove_file(&old_thumb);
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return Json(serde_json::json!({ "changed": false })).into_response(),
    };

    if let Ok(Some(existing)) = queries::get_photo_by_path(&conn, &path_str) {
        if meta.date_taken.is_none() {
            meta.date_taken = existing.date_taken;
        }
        if meta.latitude.is_none() {
            meta.latitude = existing.latitude;
        }
        if meta.longitude.is_none() {
            meta.longitude = existing.longitude;
        }
        if meta.duration.is_none() {
            meta.duration = existing.duration;
        }
        if meta.fps.is_none() {
            meta.fps = existing.fps;
        }
        if meta.video_codec.is_none() {
            meta.video_codec = existing.video_codec;
        }
        if meta.width == 0 {
            meta.width = existing.width.unwrap_or(0);
        }
        if meta.height == 0 {
            meta.height = existing.height.unwrap_or(0);
        }
        if meta.camera_make.is_none() {
            meta.camera_make = existing.camera_make;
        }
        if meta.camera_model.is_none() {
            meta.camera_model = existing.camera_model;
        }
        if meta.f_stop.is_none() {
            meta.f_stop = existing.f_stop;
        }
        if meta.exposure_time.is_none() {
            meta.exposure_time = existing.exposure_time;
        }
        if meta.focal_length.is_none() {
            meta.focal_length = existing.focal_length;
        }
        if meta.iso.is_none() {
            meta.iso = existing.iso;
        }
    }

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
            path_str
        ],
    );

    if let Ok(Some(photo)) = queries::get_photo_by_path(&conn, &path_str) {
        state.clear_api_cache();
        return Json(serde_json::json!({ "changed": true, "photo": photo })).into_response();
    }

    Json(serde_json::json!({ "changed": false })).into_response()
}

#[derive(Deserialize)]
pub struct PhotoPathPayload {
    pub photo_path: Option<String>,
    pub path: Option<String>,
}

pub async fn open_photo_system(Json(payload): Json<PhotoPathPayload>) -> impl IntoResponse {
    let Some(p) = payload.photo_path.or(payload.path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    };
    if !Path::new(&p).exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    }
    match open::that_detached(&p) {
        Ok(_) => Json(serde_json::json!({ "success": true })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn open_photo_folder(Json(payload): Json<PhotoPathPayload>) -> impl IntoResponse {
    let Some(p) = payload.photo_path.or(payload.path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    };
    let pb = PathBuf::from(&p);
    if !pb.exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    }
    let abs = std::fs::canonicalize(&pb).unwrap_or(pb);
    // Strip \\?\ prefix from canonicalize on Windows so explorer.exe selects cleanly
    let abs_clean = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    match Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", abs_clean))
        .spawn()
    {
        Ok(_) => Json(serde_json::json!({ "success": true })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn refresh_photo_metadata(
    State(state): State<AppState>,
    Json(payload): Json<PhotoPathPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.photo_path.or(payload.path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    };
    let pb = PathBuf::from(&photo_path);
    if !pb.exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    }

    let mut meta = extract_full_media_metadata(
        &pb,
        &state.config.thumbnails_dir,
        &state.config.ffmpeg_bin,
        &state.config.ffprobe_bin,
    );

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let existing = queries::get_photo_by_path(&conn, &photo_path).ok().flatten();
    let mut place_name = None;

    if let Some(ref ex) = existing {
        if meta.date_taken.is_none() { meta.date_taken = ex.date_taken.clone(); }
        if meta.latitude.is_none() { meta.latitude = ex.latitude; }
        if meta.longitude.is_none() { meta.longitude = ex.longitude; }
        if meta.duration.is_none() { meta.duration = ex.duration; }
        if meta.fps.is_none() { meta.fps = ex.fps; }
        if meta.video_codec.is_none() { meta.video_codec = ex.video_codec.clone(); }
        if meta.width == 0 { meta.width = ex.width.unwrap_or(0); }
        if meta.height == 0 { meta.height = ex.height.unwrap_or(0); }
        if meta.camera_make.is_none() { meta.camera_make = ex.camera_make.clone(); }
        if meta.camera_model.is_none() { meta.camera_model = ex.camera_model.clone(); }
        if meta.f_stop.is_none() { meta.f_stop = ex.f_stop; }
        if meta.exposure_time.is_none() { meta.exposure_time = ex.exposure_time.clone(); }
        if meta.focal_length.is_none() { meta.focal_length = ex.focal_length; }
        if meta.iso.is_none() { meta.iso = ex.iso; }

        if let (Some(lat), Some(lon)) = (meta.latitude, meta.longitude) {
            if ex.latitude != meta.latitude || ex.longitude != meta.longitude || ex.place_name.is_none() {
                place_name = geocode::reverse_geocode(&conn, &state, lat, lon);
            }
        }
        if place_name.is_none() {
            place_name = ex.place_name.clone();
        }
    } else if let (Some(lat), Some(lon)) = (meta.latitude, meta.longitude) {
        place_name = geocode::reverse_geocode(&conn, &state, lat, lon);
    }

    let _ = conn.execute(
        "UPDATE photos SET
            date_taken = ?, width = ?, height = ?, size = ?, file_type = ?,
            latitude = ?, longitude = ?, place_name = ?,
            camera_make = ?, camera_model = ?, f_stop = ?, exposure_time = ?, focal_length = ?, iso = ?,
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
            place_name,
            meta.camera_make,
            meta.camera_model,
            meta.f_stop,
            meta.exposure_time,
            meta.focal_length,
            meta.iso,
            meta.duration,
            meta.fps,
            meta.video_codec,
            photo_path
        ],
    );

    let new_faces = ai::detect_faces_on_photo_dedup(&conn, &state, &pb, 0.8);
    if new_faces > 0 {
        ai::run_incremental_clustering(&conn);
    }

    let Some(updated) = queries::get_photo_by_path(&conn, &photo_path).ok().flatten() else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to retrieve updated record" })),
        )
            .into_response();
    };

    let filename = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let mut filename_date = None;
    let mut has_date_mismatch = false;

    if let Some(caps) = re_filename_date().captures(filename) {
        let candidate = format!(
            "{}-{}-{} {}:{}:{}",
            &caps[1], &caps[2], &caps[3], &caps[4], &caps[5], &caps[6]
        );
        if let Ok(dt_file) = NaiveDateTime::parse_from_str(&candidate, "%Y-%m-%d %H:%M:%S") {
            filename_date = Some(candidate);
            if let Some(ref db_date) = updated.date_taken {
                if let Ok(dt_db) = NaiveDateTime::parse_from_str(db_date, "%Y-%m-%d %H:%M:%S") {
                    if (dt_file - dt_db).num_seconds().abs() > 60 {
                        has_date_mismatch = true;
                    }
                } else {
                    has_date_mismatch = true;
                }
            } else {
                has_date_mismatch = true;
            }
        }
    }

    state.clear_api_cache();
    Json(serde_json::json!({
        "success": true,
        "photo": updated,
        "filename_date": filename_date,
        "has_date_mismatch": has_date_mismatch
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct RenamePhotoPayload {
    pub photo_path: Option<String>,
    pub new_filename: Option<String>,
}

pub async fn rename_photo(
    State(state): State<AppState>,
    Json(payload): Json<RenamePhotoPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.photo_path else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Original file not found" }))).into_response();
    };
    let old_pb = PathBuf::from(&photo_path);
    if !old_pb.exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Original file not found" }))).into_response();
    }
    let Some(mut new_filename) = payload.new_filename.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "New filename required" }))).into_response();
    };

    if let Some(old_ext) = old_pb.extension().and_then(|e| e.to_str()) {
        let dot_ext = format!(".{}", old_ext);
        if !new_filename.to_lowercase().ends_with(&dot_ext.to_lowercase()) {
            new_filename.push_str(&dot_ext);
        }
    }

    let parent = old_pb.parent().unwrap_or(Path::new("."));
    let new_pb = parent.join(&new_filename);
    let new_path = new_pb.to_string_lossy().to_string();

    if new_pb.exists() && new_path.to_lowercase() != photo_path.to_lowercase() {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "A file with that name already exists" }))).into_response();
    }

    if let Err(e) = std::fs::rename(&old_pb, &new_pb) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }

    let db_res = (|| -> anyhow::Result<()> {
        let conn = state.db_pool.get()?;
        conn.execute_batch("PRAGMA foreign_keys = OFF; BEGIN TRANSACTION;")?;
        let r = (|| -> rusqlite::Result<()> {
            conn.execute(
                "UPDATE photos SET path = ?, filename = ? WHERE path = ?",
                params![new_path, new_filename, photo_path],
            )?;
            conn.execute(
                "UPDATE faces SET photo_path = ? WHERE photo_path = ?",
                params![new_path, photo_path],
            )?;
            conn.execute(
                "UPDATE album_photos SET photo_path = ? WHERE photo_path = ?",
                params![new_path, photo_path],
            )?;
            conn.execute(
                "UPDATE photo_embeddings SET photo_path = ? WHERE photo_path = ?",
                params![new_path, photo_path],
            )?;
            conn.execute(
                "UPDATE photos_fts SET path = ? WHERE path = ?",
                params![new_path, photo_path],
            )?;
            Ok(())
        })();
        match r {
            Ok(_) => conn.execute_batch("COMMIT; PRAGMA foreign_keys = ON;")?,
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK; PRAGMA foreign_keys = ON;");
                return Err(e.into());
            }
        }
        Ok(())
    })();

    if let Err(e) = db_res {
        let _ = std::fs::rename(&new_pb, &old_pb);
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }

    let old_thumb = thumbnail::get_thumbnail_path(&photo_path, &state.config.thumbnails_dir);
    let new_thumb = thumbnail::get_thumbnail_path(&new_path, &state.config.thumbnails_dir);
    if old_thumb.exists() && !new_thumb.exists() {
        let _ = std::fs::rename(&old_thumb, &new_thumb);
    }

    state.clear_api_cache();
    Json(serde_json::json!({
        "success": true,
        "new_path": new_path,
        "new_filename": new_filename
    }))
    .into_response()
}

pub async fn fix_date_from_filename(
    State(state): State<AppState>,
    Json(payload): Json<PhotoPathPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.photo_path.or(payload.path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    };
    let pb = PathBuf::from(&photo_path);
    if !pb.exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    }

    let filename = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let Some(caps) = re_filename_date().captures(filename) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Filename does not match standard date pattern" }))).into_response();
    };
    let new_date_str = format!(
        "{}-{}-{} {}:{}:{}",
        &caps[1], &caps[2], &caps[3], &caps[4], &caps[5], &caps[6]
    );
    if NaiveDateTime::parse_from_str(&new_date_str, "%Y-%m-%d %H:%M:%S").is_err() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid date components in filename" }))).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let _ = conn.execute(
        "UPDATE photos SET date_taken = ? WHERE path = ?",
        params![new_date_str, photo_path],
    );
    exif::save_date_to_file_and_system(&pb, &new_date_str);
    state.clear_api_cache();

    Json(serde_json::json!({ "success": true, "date_taken": new_date_str })).into_response()
}

pub async fn serve_face_crop(
    State(state): State<AppState>,
    AxumPath(face_id): AxumPath<i64>,
) -> Response {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "DB error").into_response(),
    };

    let row: Option<(String, i64, i64, i64, i64)> = conn
        .query_row(
            "SELECT photo_path, x, y, w, h FROM faces WHERE id = ?",
            [face_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .ok();

    let Some((photo_path, x, y, w, h)) = row else {
        return (StatusCode::NOT_FOUND, "Face not found").into_response();
    };

    let pb = PathBuf::from(&photo_path);
    let source_path = if is_video_path(&pb) {
        thumbnail::get_thumbnail_path(&photo_path, &state.config.thumbnails_dir)
    } else {
        pb
    };

    if !source_path.exists() {
        return (StatusCode::NOT_FOUND, "Source photo not found").into_response();
    }

    let ffmpeg = state.config.ffmpeg_bin.clone();
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let img = thumbnail::decode_image_with_orientation(&source_path, &ffmpeg)?;
        let img_w = img.width() as i64;
        let img_h = img.height() as i64;
        if img_w <= 0 || img_h <= 0 {
            anyhow::bail!("Invalid image dims");
        }

        let center_x = x + w / 2;
        let center_y = y + h / 2;
        let size_limit = w.max(h).max(1);
        let crop_size = (size_limit * 2).min(img_w).min(img_h).max(1);

        let mut left = center_x - crop_size / 2;
        let mut top = center_y - crop_size / 2;
        if left < 0 {
            left = 0;
        } else if left + crop_size > img_w {
            left = (img_w - crop_size).max(0);
        }
        if top < 0 {
            top = 0;
        } else if top + crop_size > img_h {
            top = (img_h - crop_size).max(0);
        }

        let cropped = img.crop_imm(left as u32, top as u32, crop_size as u32, crop_size as u32);
        let resized = cropped.resize_exact(150, 150, FilterType::Lanczos3);
        thumbnail::encode_jpeg_bytes(&resized, 85)
    })
    .await;

    match res {
        Ok(Ok(bytes)) => ([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "Failed to crop face").into_response(),
    }
}

pub async fn get_photo_faces(
    State(state): State<AppState>,
    AxumPath(photo_path): AxumPath<String>,
) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let db_path = resolve_db_photo_path(&conn, &photo_path);

    let mut stmt = match conn.prepare(
        "SELECT f.id, f.x, f.y, f.w, f.h, p.id, p.name, p.cover_face_id
         FROM faces f
         LEFT JOIN people p ON f.person_id = p.id
         WHERE f.photo_path = ? AND (f.is_manual != -1 OR f.is_manual IS NULL)",
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let faces: Vec<serde_json::Value> = stmt
        .query_map([&db_path], |r| {
            let face_id: i64 = r.get(0)?;
            let x: i64 = r.get(1)?;
            let y: i64 = r.get(2)?;
            let w: i64 = r.get(3)?;
            let h: i64 = r.get(4)?;
            let person_id: Option<i64> = r.get(5)?;
            let raw_name: Option<String> = r.get(6)?;
            let cover_face_id: Option<i64> = r.get(7)?;
            let person_name = match (raw_name, person_id) {
                (Some(n), _) if !n.is_empty() => n,
                (_, Some(pid)) => format!("Person {}", pid),
                _ => format!("Unnamed Person {}", face_id),
            };
            Ok(serde_json::json!({
                "face_id": face_id,
                "x": x,
                "y": y,
                "w": w,
                "h": h,
                "person_id": person_id,
                "person_name": person_name,
                "cover_face_id": cover_face_id
            }))
        })
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .collect();

    Json(faces).into_response()
}

pub async fn get_photo_albums(
    State(state): State<AppState>,
    AxumPath(photo_path): AxumPath<String>,
) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let db_path = resolve_db_photo_path(&conn, &photo_path);

    let mut stmt = match conn.prepare(
        "SELECT a.id, a.name
         FROM albums a
         JOIN album_photos ap ON a.id = ap.album_id
         WHERE ap.photo_path = ?",
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let albums: Vec<serde_json::Value> = stmt
        .query_map([&db_path], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?
            }))
        })
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .collect();

    Json(albums).into_response()
}

#[derive(Deserialize)]
pub struct CopyPhotosPayload {
    #[serde(default)]
    pub photos: Vec<String>,
    #[serde(default)]
    pub destination: String,
}

pub async fn copy_photos(Json(payload): Json<CopyPhotosPayload>) -> impl IntoResponse {
    if payload.photos.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "No photos provided" }))).into_response();
    }
    let dest = payload.destination.trim();
    if dest.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "No destination folder path provided" }))).into_response();
    }
    let dest_dir = PathBuf::from(dest);
    if !dest_dir.exists() {
        if let Err(e) = std::fs::create_dir_all(&dest_dir) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("Failed to create destination folder: {}", e) })),
            )
                .into_response();
        }
    }

    let mut count = 0usize;
    let mut errors = Vec::new();
    for p in &payload.photos {
        let src = Path::new(p);
        if src.exists() {
            let fname = src.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            let mut target = dest_dir.join(fname);
            if target.exists() {
                let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
                let ext = src
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e))
                    .unwrap_or_default();
                let mut i = 1usize;
                while target.exists() {
                    target = dest_dir.join(format!("{}_{}{}", stem, i, ext));
                    i += 1;
                }
            }
            match std::fs::copy(src, &target) {
                Ok(_) => count += 1,
                Err(e) => errors.push(format!("{}: {}", fname, e)),
            }
        }
    }

    if !errors.is_empty() {
        Json(serde_json::json!({ "success": true, "count": count, "errors": errors })).into_response()
    } else {
        Json(serde_json::json!({ "success": true, "count": count })).into_response()
    }
}

#[derive(Deserialize)]
pub struct EditMetadataPayload {
    pub photo_path: Option<String>,
    pub date_taken: Option<String>,
    pub place_name: Option<String>,
    pub latitude: Option<serde_json::Value>,
    pub longitude: Option<serde_json::Value>,
}

fn parse_optional_coord(val: &serde_json::Value) -> Result<Option<f64>, ()> {
    match val {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(s) => {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                s.trim().parse::<f64>().map(Some).map_err(|_| ())
            }
        }
        serde_json::Value::Number(n) => n.as_f64().map(Some).ok_or(()),
        _ => Err(()),
    }
}

pub async fn edit_metadata(
    State(state): State<AppState>,
    Json(payload): Json<EditMetadataPayload>,
) -> impl IntoResponse {
    let Some(path) = payload.photo_path else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing photo path" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if conn
        .query_row("SELECT path FROM photos WHERE path = ?", [&path], |r| r.get::<_, String>(0))
        .is_err()
    {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Photo not found" }))).into_response();
    }

    let mut updates: Vec<&str> = Vec::new();
    let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

    if let Some(ref dt) = payload.date_taken {
        updates.push("date_taken = ?");
        let t = dt.trim();
        params.push(Box::new(if t.is_empty() { None } else { Some(t.to_string()) }));
    }
    if let Some(ref pn) = payload.place_name {
        updates.push("place_name = ?");
        let t = pn.trim();
        params.push(Box::new(if t.is_empty() { None } else { Some(t.to_string()) }));
    }
    if let Some(ref lat_v) = payload.latitude {
        match parse_optional_coord(lat_v) {
            Ok(v) => {
                updates.push("latitude = ?");
                params.push(Box::new(v));
            }
            Err(_) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Latitude must be a number" }))).into_response(),
        }
    }
    if let Some(ref lon_v) = payload.longitude {
        match parse_optional_coord(lon_v) {
            Ok(v) => {
                updates.push("longitude = ?");
                params.push(Box::new(v));
            }
            Err(_) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Longitude must be a number" }))).into_response(),
        }
    }

    if updates.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "No update values provided" }))).into_response();
    }

    params.push(Box::new(path.clone()));
    let sql = format!("UPDATE photos SET {} WHERE path = ?", updates.join(", "));
    let slice_params: Vec<&dyn rusqlite::ToSql> = params.iter().map(|b| b.as_ref()).collect();
    if let Err(e) = conn.execute(&sql, slice_params.as_slice()) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }

    if let Some(ref dt) = payload.date_taken {
        if !dt.trim().is_empty() {
            exif::save_date_to_file_and_system(Path::new(&path), dt);
        }
    }

    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

#[derive(Deserialize)]
pub struct SinglePathPayload {
    pub path: Option<String>,
    pub search_dir: Option<String>,
}

pub async fn deep_scan_photo(
    State(state): State<AppState>,
    Json(payload): Json<SinglePathPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.path else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    };
    let pb = PathBuf::from(&photo_path);
    if !pb.exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let added = ai::detect_faces_on_photo_dedup(&conn, &state, &pb, 0.47);
    if added > 0 {
        ai::run_incremental_clustering(&conn);
    }
    state.clear_api_cache();

    Json(serde_json::json!({ "success": true, "new_faces_count": added })).into_response()
}

pub async fn find_missing_photo(
    State(state): State<AppState>,
    Json(payload): Json<SinglePathPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.path else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing path" }))).into_response();
    };

    let basename = Path::new(&photo_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    let mut found_path: Option<String> = None;
    if let Some(ref sd) = payload.search_dir {
        let s_pb = Path::new(sd);
        if s_pb.is_file() {
            found_path = Some(sd.clone());
        } else if s_pb.is_dir() {
            for e in WalkDir::new(s_pb).into_iter().filter_map(Result::ok) {
                if e.path().is_file()
                    && e.path().file_name().and_then(|n| n.to_str()) == Some(basename.as_str())
                {
                    found_path = Some(e.path().to_string_lossy().to_string());
                    break;
                }
            }
        }
    } else if let Some(root) = state.get_scan_root() {
        for e in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            if e.path().is_file()
                && e.path().file_name().and_then(|n| n.to_str()) == Some(basename.as_str())
            {
                found_path = Some(e.path().to_string_lossy().to_string());
                break;
            }
        }
    }

    if let Some(new_p) = found_path {
        let conn = match state.db_pool.get() {
            Ok(c) => c,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
        };
        let _ = conn.execute_batch("PRAGMA foreign_keys = OFF;");
        let _ = conn.execute("UPDATE photos SET path = ? WHERE path = ?", params![new_p, photo_path]);
        let _ = conn.execute("UPDATE faces SET photo_path = ? WHERE photo_path = ?", params![new_p, photo_path]);
        let _ = conn.execute("UPDATE album_photos SET photo_path = ? WHERE photo_path = ?", params![new_p, photo_path]);
        let _ = conn.execute("UPDATE photo_embeddings SET photo_path = ? WHERE photo_path = ?", params![new_p, photo_path]);
        let _ = conn.execute("UPDATE photos_fts SET path = ? WHERE path = ?", params![new_p, photo_path]);
        let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");

        let old_thumb = thumbnail::get_thumbnail_path(&photo_path, &state.config.thumbnails_dir);
        let new_thumb = thumbnail::get_thumbnail_path(&new_p, &state.config.thumbnails_dir);
        if old_thumb.exists() && !new_thumb.exists() {
            let _ = std::fs::rename(&old_thumb, &new_thumb);
        }
        state.clear_api_cache();
        Json(serde_json::json!({ "success": true, "new_path": new_p })).into_response()
    } else {
        Json(serde_json::json!({ "success": false, "error": "not_found" })).into_response()
    }
}

pub async fn delete_photo_record(
    State(state): State<AppState>,
    Json(payload): Json<SinglePathPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.path else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing path" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };
    let _ = queries::completely_delete_photo_data(
        &conn,
        &photo_path,
        &state.config.thumbnails_dir,
        &state.config.faces_dir,
    );
    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

pub async fn refresh_single_photo(
    State(state): State<AppState>,
    Json(payload): Json<SinglePathPayload>,
) -> impl IntoResponse {
    let Some(photo_path) = payload.path else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "file_missing" }))).into_response();
    };
    let pb = PathBuf::from(&photo_path);
    if !pb.exists() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "file_missing" }))).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let meta = extract_full_media_metadata(
        &pb,
        &state.config.thumbnails_dir,
        &state.config.ffmpeg_bin,
        &state.config.ffprobe_bin,
    );

    let mut place = None;
    if let (Some(lat), Some(lon)) = (meta.latitude, meta.longitude) {
        let lat_r = (lat * 1000.0).round() / 1000.0;
        let lon_r = (lon * 1000.0).round() / 1000.0;
        let _ = conn.execute(
            "DELETE FROM geocoding_cache WHERE lat_rounded = ? AND lon_rounded = ?",
            params![lat_r, lon_r],
        );
        place = geocode::reverse_geocode(&conn, &state, lat, lon);
    }

    let _ = conn.execute(
        "UPDATE photos SET date_taken = ?, width = ?, height = ?, size = ?, file_type = ?, latitude = ?, longitude = ?, place_name = ? WHERE path = ?",
        params![
            meta.date_taken,
            meta.width,
            meta.height,
            meta.size,
            meta.file_type,
            meta.latitude,
            meta.longitude,
            place,
            photo_path
        ],
    );

    let _ = conn.execute(
        "DELETE FROM faces WHERE photo_path = ? AND (is_manual = 0 OR is_manual IS NULL)",
        [&photo_path],
    );

    let added = ai::detect_faces_on_photo_dedup(&conn, &state, &pb, 0.8);
    if added > 0 {
        ai::run_incremental_clustering(&conn);
    }

    state.clear_api_cache();
    Json(serde_json::json!({
        "success": true,
        "width": meta.width,
        "height": meta.height
    }))
    .into_response()
}
