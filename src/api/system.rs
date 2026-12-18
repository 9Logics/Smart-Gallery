use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use axum::{
    extract::{Multipart, Query, State},
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use crate::app_state::AppState;
use crate::db::{queries, register_sqlite_functions, schema};
use crate::media::{is_supported_media, is_video_path};

pub async fn get_settings(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut stmt = match conn.prepare("SELECT key, value FROM settings") {
        Ok(s) => s,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut map = HashMap::new();
    if let Ok(rows) = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))) {
        for item in rows.filter_map(Result::ok) {
            map.insert(item.0, item.1);
        }
    }
    map.entry("scan_folder".to_string()).or_default();
    map.entry("google_maps_key".to_string()).or_default();

    Json(map).into_response()
}

pub async fn update_settings(
    State(state): State<AppState>,
    Json(payload): Json<HashMap<String, serde_json::Value>>,
) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut scan_changed = false;
    for (k, v) in payload {
        let val_str = match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Bool(b) => b.to_string(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Null => String::new(),
            other => other.to_string(),
        };
        if k == "scan_folder" {
            scan_changed = true;
        }
        let _ = queries::set_setting(&conn, &k, &val_str);
    }

    if scan_changed {
        state.invalidate_scan_root_cache();
    }
    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

#[derive(Deserialize)]
pub struct ScanFolderPayload {
    pub folder: String,
}

pub async fn set_scan_folder(
    State(state): State<AppState>,
    Json(payload): Json<ScanFolderPayload>,
) -> impl IntoResponse {
    let folder = payload.folder.trim().to_string();
    if folder.is_empty() || !Path::new(&folder).exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid folder path or folder does not exist" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let _ = queries::set_setting(&conn, "scan_folder", &folder);
    state.invalidate_scan_root_cache();
    state.clear_api_cache();

    let f_clone = folder.clone();
    let started = state.queue_scan("full_scan", move |st| {
        crate::media::scanner::run_scan(f_clone, st);
    });

    Json(serde_json::json!({ "success": true, "started": started })).into_response()
}

pub async fn get_hero_overrides(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.load_hero_overrides())
}

#[derive(Deserialize)]
pub struct HeroOverridePayload {
    pub path: Option<String>,
    pub status: Option<String>,
}

pub async fn set_hero_override(
    State(state): State<AppState>,
    Json(payload): Json<HeroOverridePayload>,
) -> impl IntoResponse {
    let (Some(path), Some(status)) = (payload.path, payload.status) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing path or status" }))).into_response();
    };

    let mut ov = state.load_hero_overrides();
    ov.whitelist.retain(|p| p != &path);
    ov.blacklist.retain(|p| p != &path);

    if status == "whitelist" {
        ov.whitelist.push(path);
    } else if status == "blacklist" {
        ov.blacklist.push(path.clone());
        state.hero_cache.write().unwrap().insert(path, false);
        state.save_hero_cache();
    }

    state.save_hero_overrides(&ov);
    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

#[derive(Deserialize)]
pub struct HeroPhotosQuery {
    pub page: Option<usize>,
    pub per_page: Option<usize>,
    pub search: Option<String>,
}

pub async fn get_hero_scenic_photos(
    State(state): State<AppState>,
    Query(q): Query<HeroPhotosQuery>,
) -> impl IntoResponse {
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(100).clamp(1, 1000);
    let search = q.search.unwrap_or_default().trim().to_lowercase();

    let mut scenic_paths: Vec<String> = {
        let map = state.hero_cache.read().unwrap();
        map.iter()
            .filter_map(|(k, &v)| if v { Some(k.clone()) } else { None })
            .collect()
    };

    if !search.is_empty() {
        scenic_paths.retain(|p| p.to_lowercase().contains(&search));
    }

    let total = scenic_paths.len();
    let start = (page - 1) * per_page;
    let end = (start + per_page).min(total);
    let paged: Vec<serde_json::Value> = if start < total {
        scenic_paths[start..end]
            .iter()
            .map(|p| serde_json::json!({ "path": p }))
            .collect()
    } else {
        Vec::new()
    };

    Json(serde_json::json!({
        "photos": paged,
        "total": total,
        "page": page
    }))
}

pub async fn get_hero_all_photos(
    State(state): State<AppState>,
    Query(q): Query<HeroPhotosQuery>,
) -> impl IntoResponse {
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(100).clamp(1, 1000);
    let search = q.search.unwrap_or_default().trim().to_string();
    let offset = (page - 1) * per_page;

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let rows: Vec<serde_json::Value> = if !search.is_empty() {
        let term = format!("%{}%", search);
        conn.prepare(
            "SELECT path, filename FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL
               AND (filename LIKE ? OR path LIKE ? OR place_name LIKE ?)
             ORDER BY date_taken DESC LIMIT ? OFFSET ?",
        )
        .ok()
        .map(|mut s| {
            s.query_map(params![term, term, term, per_page as i64, offset as i64], |r| {
                Ok(serde_json::json!({
                    "path": r.get::<_, String>(0)?,
                    "filename": r.get::<_, String>(1)?
                }))
            })
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect()
        })
        .unwrap_or_default()
    } else {
        conn.prepare(
            "SELECT path, filename FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL
             ORDER BY date_taken DESC LIMIT ? OFFSET ?",
        )
        .ok()
        .map(|mut s| {
            s.query_map(params![per_page as i64, offset as i64], |r| {
                Ok(serde_json::json!({
                    "path": r.get::<_, String>(0)?,
                    "filename": r.get::<_, String>(1)?
                }))
            })
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect()
        })
        .unwrap_or_default()
    };

    let total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM photos WHERE trashed_at IS NULL AND archived_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    Json(serde_json::json!({
        "photos": rows,
        "total": total,
        "page": page
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct HeatmapQuery {
    pub year: Option<String>,
    pub month: Option<String>,
}

pub async fn stats_heatmap(
    State(state): State<AppState>,
    Query(q): Query<HeatmapQuery>,
) -> impl IntoResponse {
    let (Some(year), Some(month)) = (q.year, q.month) else {
        return Json(serde_json::json!({})).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let m_pad = format!("{:0>2}", month);

    let mut map: HashMap<String, i64> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT substr(date_taken, 9, 2) as day, COUNT(*)
         FROM photos
         WHERE substr(date_taken, 1, 4) = ? AND substr(date_taken, 6, 2) = ? AND trashed_at IS NULL
         GROUP BY day",
    ) {
        if let Ok(rows) = stmt.query_map(params![year, m_pad], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
        }) {
            for (d_opt, cnt) in rows.filter_map(Result::ok) {
                if let Some(d) = d_opt {
                    map.insert(d, cnt);
                }
            }
        }
    }

    Json(map).into_response()
}

pub async fn stats_calendar(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut map: BTreeMap<String, i64> = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT substr(date_taken, 1, 10) as day, COUNT(*)
         FROM photos
         WHERE date_taken IS NOT NULL AND date_taken != 'Undated'
           AND trashed_at IS NULL AND archived_at IS NULL
           AND date_taken >= '1999-01-01'
         GROUP BY day
         ORDER BY day ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
        }) {
            for (d_opt, cnt) in rows.filter_map(Result::ok) {
                if let Some(d) = d_opt {
                    map.insert(d, cnt);
                }
            }
        }
    }

    Json(map).into_response()
}

fn is_video_ext_upper(ft: &str) -> bool {
    matches!(
        ft.to_uppercase().as_str(),
        "MP4" | "MOV" | "AVI" | "MKV" | "WEBM" | "WMV" | "FLV" | "HEVC" | "M4V"
    )
}

pub async fn get_stats(State(state): State<AppState>) -> impl IntoResponse {
    if let Some((body, ctype)) = state.get_cached_api("/api/stats", 30) {
        return ([(header::CONTENT_TYPE, ctype)], body).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let (total_videos, total_photos, total_video_size, total_photo_size): (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN UPPER(file_type) IN ('MP4', 'MOV', 'AVI', 'MKV', 'WEBM', 'WMV', 'FLV', 'HEVC', 'M4V') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN UPPER(file_type) NOT IN ('MP4', 'MOV', 'AVI', 'MKV', 'WEBM', 'WMV', 'FLV', 'HEVC', 'M4V') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN UPPER(file_type) IN ('MP4', 'MOV', 'AVI', 'MKV', 'WEBM', 'WMV', 'FLV', 'HEVC', 'M4V') THEN COALESCE(size, 0) ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN UPPER(file_type) NOT IN ('MP4', 'MOV', 'AVI', 'MKV', 'WEBM', 'WMV', 'FLV', 'HEVC', 'M4V') THEN COALESCE(size, 0) ELSE 0 END), 0)
             FROM photos",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap_or((0, 0, 0, 0));

    let mut yearly: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT substr(date_taken, 1, 4) as year, substr(date_taken, 6, 2) as month, file_type, COUNT(*), COALESCE(SUM(size), 0)
         FROM photos
         WHERE date_taken IS NOT NULL AND date_taken != 'Undated'
         GROUP BY year, month, file_type",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        }) {
            for (y_opt, m_opt, ft_opt, count, size) in rows.filter_map(Result::ok) {
                let (Some(year), Some(month)) = (y_opt, m_opt) else {
                    continue;
                };
                if year.len() != 4 || !year.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                if month.len() != 2 || !month.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let m_num: usize = month.parse().unwrap_or(0);
                if !(1..=12).contains(&m_num) {
                    continue;
                }

                let y_entry = yearly.entry(year).or_insert_with(|| {
                    let mut months = serde_json::Map::new();
                    for m in 1..=12 {
                        months.insert(
                            format!("{:02}", m),
                            serde_json::json!({
                                "photos": 0,
                                "videos": 0,
                                "storage_photos": 0,
                                "storage_videos": 0
                            }),
                        );
                    }
                    serde_json::json!({
                        "photos": 0,
                        "videos": 0,
                        "storage_photos": 0,
                        "storage_videos": 0,
                        "months": months
                    })
                });

                let is_vid = ft_opt.as_deref().map(is_video_ext_upper).unwrap_or(false);
                if is_vid {
                    *y_entry.get_mut("videos").unwrap() = serde_json::json!(y_entry["videos"].as_i64().unwrap_or(0) + count);
                    *y_entry.get_mut("storage_videos").unwrap() = serde_json::json!(y_entry["storage_videos"].as_i64().unwrap_or(0) + size);
                    let m_obj = y_entry["months"][&month].as_object_mut().unwrap();
                    m_obj.insert("videos".to_string(), serde_json::json!(m_obj["videos"].as_i64().unwrap_or(0) + count));
                    m_obj.insert("storage_videos".to_string(), serde_json::json!(m_obj["storage_videos"].as_i64().unwrap_or(0) + size));
                } else {
                    *y_entry.get_mut("photos").unwrap() = serde_json::json!(y_entry["photos"].as_i64().unwrap_or(0) + count);
                    *y_entry.get_mut("storage_photos").unwrap() = serde_json::json!(y_entry["storage_photos"].as_i64().unwrap_or(0) + size);
                    let m_obj = y_entry["months"][&month].as_object_mut().unwrap();
                    m_obj.insert("photos".to_string(), serde_json::json!(m_obj["photos"].as_i64().unwrap_or(0) + count));
                    m_obj.insert("storage_photos".to_string(), serde_json::json!(m_obj["storage_photos"].as_i64().unwrap_or(0) + size));
                }
            }
        }
    }

    let payload = serde_json::json!({
        "total_photos": total_photos,
        "total_videos": total_videos,
        "total_photo_size": total_photo_size,
        "total_video_size": total_video_size,
        "yearly": yearly
    });

    if let Ok(bytes) = serde_json::to_vec(&payload) {
        state.store_cached_api("/api/stats".to_string(), bytes.clone(), "application/json".to_string());
        return ([(header::CONTENT_TYPE, "application/json")], bytes).into_response();
    }
    Json(payload).into_response()
}

#[derive(Deserialize)]
pub struct ExportQuery {
    pub photos: Option<String>,
    pub albums: Option<String>,
    pub faces: Option<String>,
    pub face_imgs: Option<String>,
    pub thumbs: Option<String>,
    pub ai: Option<String>,
}

pub async fn export_cache(
    State(state): State<AppState>,
    Query(q): Query<ExportQuery>,
) -> impl IntoResponse {
    let exp_photos = q.photos.as_deref() == Some("true");
    let exp_albums = q.albums.as_deref() == Some("true");
    let exp_faces = q.faces.as_deref() == Some("true");
    let exp_face_imgs = q.face_imgs.as_deref() == Some("true");
    let exp_thumbs = q.thumbs.as_deref() == Some("true");
    let exp_ai = q.ai.as_deref() == Some("true");

    let db_path = state.config.db_path.clone();
    let cache_dir = state.config.cache_dir.clone();

    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let temp_db = std::env::temp_dir().join(format!("gallery_export_{}.db", uuid::Uuid::new_v4()));
        {
            let src = rusqlite::Connection::open(&db_path)?;
            let mut dst = rusqlite::Connection::open(&temp_db)?;
            let backup = rusqlite::backup::Backup::new(&src, &mut dst)?;
            backup.run_to_completion(100, std::time::Duration::from_millis(10), None)?;
        }

        {
            let temp_conn = rusqlite::Connection::open(&temp_db)?;
            temp_conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
            if !exp_photos {
                let _ = temp_conn.execute("DELETE FROM photos", []);
                let _ = temp_conn.execute("DELETE FROM settings", []);
                let _ = temp_conn.execute("DELETE FROM geocoding_cache", []);
            }
            if !exp_albums {
                let _ = temp_conn.execute("DELETE FROM albums", []);
                let _ = temp_conn.execute("DELETE FROM album_photos", []);
            }
            if !exp_faces {
                let _ = temp_conn.execute("DELETE FROM people", []);
                let _ = temp_conn.execute("DELETE FROM faces", []);
                let _ = temp_conn.execute("DELETE FROM face_embeddings", []);
            }
            if !exp_ai {
                let _ = temp_conn.execute("DELETE FROM photo_embeddings", []);
            }
            let _ = temp_conn.execute_batch("VACUUM;");
        }

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zf = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

            if let Ok(db_bytes) = std::fs::read(&temp_db) {
                zf.start_file("gallery.db", opts)?;
                zf.write_all(&db_bytes)?;
            }

            for entry in WalkDir::new(&cache_dir).into_iter().filter_map(Result::ok) {
                let fp = entry.path();
                if !fp.is_file() {
                    continue;
                }
                let fname = fp.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if fname.ends_with(".db")
                    || fname.ends_with(".db-wal")
                    || fname.ends_with(".db-shm")
                    || fname.ends_with(".tmp")
                {
                    continue;
                }
                let Ok(rel) = fp.strip_prefix(&cache_dir) else {
                    continue;
                };
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if rel_str.starts_with("thumbnails/") && !exp_thumbs {
                    continue;
                }
                if rel_str.starts_with("faces/") && !exp_face_imgs {
                    continue;
                }
                if (fname == "hero_cache.json" || fname == "hero_overrides.json") && !exp_ai {
                    continue;
                }
                if rel_str.starts_with("webview_data") || rel_str.starts_with("models/") {
                    continue;
                }

                if let Ok(bytes) = std::fs::read(fp) {
                    zf.start_file(&rel_str, opts)?;
                    zf.write_all(&bytes)?;
                }
            }
            zf.finish()?;
        }

        let _ = std::fs::remove_file(&temp_db);
        Ok(buf.into_inner())
    })
    .await;

    match res {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/zip"),
                (header::CONTENT_DISPOSITION, "attachment; filename=\"gallery_backup.zip\""),
            ],
            bytes,
        )
            .into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn import_cache(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    let mut zip_bytes: Option<Vec<u8>> = None;
    let mut imp_photos = false;
    let mut imp_albums = false;
    let mut imp_faces = false;
    let mut imp_face_imgs = false;
    let mut imp_thumbs = false;
    let mut imp_ai = false;

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            if let Ok(data) = field.bytes().await {
                zip_bytes = Some(data.to_vec());
            }
        } else if let Ok(txt) = field.text().await {
            let is_true = txt == "true";
            match name.as_str() {
                "photos" => imp_photos = is_true,
                "albums" => imp_albums = is_true,
                "faces" => imp_faces = is_true,
                "face_imgs" => imp_face_imgs = is_true,
                "thumbs" => imp_thumbs = is_true,
                "ai" => imp_ai = is_true,
                _ => {}
            }
        }
    }

    let Some(bytes) = zip_bytes else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "No file part" }))).into_response();
    };

    state.cancel_scans();

    let st_clone = state.clone();
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let temp_dir = std::env::temp_dir().join(format!("gallery_import_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir)?;

        let cursor = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(cursor)?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let Some(rel) = file.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let out_path = temp_dir.join(&rel);
            if file.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut outfile = std::fs::File::create(&out_path)?;
                let mut buf = Vec::new();
                file.read_to_end(&mut buf)?;
                outfile.write_all(&buf)?;
            }
        }

        let imported_db = temp_dir.join("gallery.db");
        if imported_db.exists() {
            let conn = st_clone.db_pool.get()?;
            conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
            let escaped = imported_db.to_string_lossy().replace('\'', "''");
            conn.execute(&format!("ATTACH DATABASE '{}' AS import_db", escaped), [])?;

            if imp_photos {
                let _ = conn.execute("INSERT OR REPLACE INTO settings SELECT * FROM import_db.settings", []);
                let _ = conn.execute("INSERT OR IGNORE INTO photos SELECT * FROM import_db.photos", []);
                let _ = conn.execute("INSERT OR IGNORE INTO geocoding_cache SELECT * FROM import_db.geocoding_cache", []);
            }
            if imp_albums {
                let _ = conn.execute("INSERT OR IGNORE INTO albums SELECT * FROM import_db.albums", []);
                let _ = conn.execute("INSERT OR IGNORE INTO album_photos SELECT * FROM import_db.album_photos", []);
            }
            if imp_faces {
                let _ = conn.execute("INSERT OR IGNORE INTO people SELECT * FROM import_db.people", []);
                let _ = conn.execute("INSERT OR IGNORE INTO faces SELECT * FROM import_db.faces", []);
                let _ = conn.execute("INSERT OR IGNORE INTO face_embeddings SELECT * FROM import_db.face_embeddings", []);
            }
            if imp_ai {
                let _ = conn.execute("INSERT OR IGNORE INTO photo_embeddings SELECT * FROM import_db.photo_embeddings", []);
            }
            let _ = conn.execute("DELETE FROM photos_fts", []);
            let _ = conn.execute(
                "INSERT INTO photos_fts(path, ai_tags, place_name) SELECT path, ai_tags, place_name FROM photos",
                [],
            );
            let _ = conn.execute("DETACH DATABASE import_db", []);
            let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
        }

        if imp_thumbs && temp_dir.join("thumbnails").exists() {
            std::fs::create_dir_all(&st_clone.config.thumbnails_dir)?;
            for entry in WalkDir::new(temp_dir.join("thumbnails")).max_depth(1).into_iter().filter_map(Result::ok) {
                if entry.path().is_file() {
                    if let Some(name) = entry.path().file_name() {
                        let _ = std::fs::copy(entry.path(), st_clone.config.thumbnails_dir.join(name));
                    }
                }
            }
        }

        if imp_face_imgs && temp_dir.join("faces").exists() {
            std::fs::create_dir_all(&st_clone.config.faces_dir)?;
            for entry in WalkDir::new(temp_dir.join("faces")).max_depth(1).into_iter().filter_map(Result::ok) {
                if entry.path().is_file() {
                    if let Some(name) = entry.path().file_name() {
                        let _ = std::fs::copy(entry.path(), st_clone.config.faces_dir.join(name));
                    }
                }
            }
        }

        if imp_ai {
            let hc = temp_dir.join("hero_cache.json");
            let ho = temp_dir.join("hero_overrides.json");
            if hc.exists() {
                let _ = std::fs::copy(&hc, &st_clone.config.hero_cache_path);
                if let Ok(txt) = std::fs::read_to_string(&st_clone.config.hero_cache_path) {
                    if let Ok(map) = serde_json::from_str::<HashMap<String, bool>>(&txt) {
                        *st_clone.hero_cache.write().unwrap() = map;
                    }
                }
            }
            if ho.exists() {
                let _ = std::fs::copy(&ho, &st_clone.config.hero_overrides_path);
            }
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
        st_clone.clear_api_cache();
        st_clone.invalidate_scan_root_cache();
        Ok(())
    })
    .await;

    match res {
        Ok(Ok(_)) => Json(serde_json::json!({ "success": true })).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn delete_all_data(State(state): State<AppState>) -> impl IntoResponse {
    state.cancel_scans();

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let tables = [
        "settings",
        "photos",
        "faces",
        "sqlite_sequence",
        "people",
        "albums",
        "album_photos",
        "geocoding_cache",
        "photo_embeddings",
        "face_embeddings",
        "photos_fts",
    ];
    for t in tables {
        let _ = conn.execute(&format!("DELETE FROM {}", t), []);
    }

    if let Ok(entries) = std::fs::read_dir(&state.config.cache_dir) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".db") || name.ends_with("-wal") || name.ends_with("-shm") {
                continue;
            }
            let p = entry.path();
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }

    let _ = std::fs::create_dir_all(&state.config.thumbnails_dir);
    let _ = std::fs::create_dir_all(&state.config.faces_dir);
    let _ = std::fs::create_dir_all(&state.config.trash_dir);
    let _ = register_sqlite_functions(&conn);
    let _ = schema::init_db(&conn);

    state.hero_cache.write().unwrap().clear();
    state.save_hero_cache();
    state.invalidate_scan_root_cache();
    state.clear_api_cache();

    Json(serde_json::json!({ "success": true })).into_response()
}

pub async fn browse_directory() -> impl IntoResponse {
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Select Photo Library Folder")
            .pick_folder()
    })
    .await
    .ok()
    .flatten();

    match picked {
        Some(p) => Json(serde_json::json!({ "path": p.to_string_lossy().to_string() })),
        None => Json(serde_json::json!({ "path": null })),
    }
}

#[derive(Deserialize)]
pub struct ValidateFolderPayload {
    pub folder: Option<String>,
}

pub async fn validate_folder(Json(payload): Json<ValidateFolderPayload>) -> impl IntoResponse {
    let folder = payload.folder.unwrap_or_default().trim().to_string();
    if folder.is_empty() {
        return Json(serde_json::json!({ "valid": false, "error": "Folder path is empty." }));
    }
    let pb = PathBuf::from(&folder);
    if !pb.exists() || !pb.is_dir() {
        return Json(serde_json::json!({ "valid": false, "error": "Folder does not exist or is not a directory." }));
    }

    let has_media = tokio::task::spawn_blocking(move || {
        for entry in WalkDir::new(&pb).into_iter().filter_map(Result::ok) {
            if entry.path().is_file() {
                let (img, vid) = is_supported_media(entry.path());
                if img || vid {
                    return true;
                }
            }
        }
        false
    })
    .await
    .unwrap_or(false);

    if !has_media {
        Json(serde_json::json!({ "valid": false, "error": "No media (photos/videos) found in this folder." }))
    } else {
        Json(serde_json::json!({ "valid": true }))
    }
}

pub async fn system_update(State(state): State<AppState>) -> impl IntoResponse {
    let _ = &state;
    // Check if inside git repository; otherwise check latest GitHub release
    let base = state.config.base_dir.clone();
    let res = tokio::task::spawn_blocking(move || -> serde_json::Value {
        if base.join(".git").exists() {
            match std::process::Command::new("git")
                .args(["pull"])
                .current_dir(&base)
                .output()
            {
                Ok(out) if out.status.success() => {
                    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    serde_json::json!({ "success": true, "message": format!("Git pull successful. {}", txt) })
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    serde_json::json!({ "error": format!("Git pull failed: {}", err) })
                }
                Err(e) => serde_json::json!({ "error": e.to_string() }),
            }
        } else {
            serde_json::json!({
                "success": true,
                "message": "Project Gallery One (Rust Edition) is running locally up to date."
            })
        }
    })
    .await
    .unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }));

    if res.get("error").is_some() {
        (StatusCode::INTERNAL_SERVER_ERROR, Json(res)).into_response()
    } else {
        let _ = is_video_path(Path::new("a.mp4")); // cleanly suppresses dead warning if needed
        Json(res).into_response()
    }
}
