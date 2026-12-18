use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::{Datelike, Local, NaiveDate};
use rand::seq::SliceRandom;
use rusqlite::params;
use serde::Deserialize;
use crate::ai;
use crate::app_state::AppState;

pub async fn api_memories_curated(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let featured_moment = conn
        .query_row(
            "SELECT path, file_type, date_taken, size, width, height, hash
             FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
             ORDER BY RANDOM() LIMIT 1",
            [],
            |r| {
                Ok(serde_json::json!({
                    "file_path": r.get::<_, String>(0)?,
                    "file_type": r.get::<_, Option<String>>(1)?,
                    "date_taken": r.get::<_, Option<String>>(2)?,
                    "size": r.get::<_, Option<i64>>(3)?,
                    "width": r.get::<_, Option<i64>>(4)?,
                    "height": r.get::<_, Option<i64>>(5)?,
                    "phash": r.get::<_, Option<String>>(6)?
                }))
            },
        )
        .ok();

    let featured_video = conn
        .query_row(
            "SELECT path, file_type, date_taken, size, width, height, hash
             FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL AND UPPER(file_type) IN ('MP4', 'MOV', 'AVI', 'MKV', 'WEBM')
             ORDER BY RANDOM() LIMIT 1",
            [],
            |r| {
                Ok(serde_json::json!({
                    "file_path": r.get::<_, String>(0)?,
                    "file_type": r.get::<_, Option<String>>(1)?,
                    "date_taken": r.get::<_, Option<String>>(2)?,
                    "size": r.get::<_, Option<i64>>(3)?,
                    "width": r.get::<_, Option<i64>>(4)?,
                    "height": r.get::<_, Option<i64>>(5)?,
                    "phash": r.get::<_, Option<String>>(6)?
                }))
            },
        )
        .ok();

    let album_pick = conn
        .query_row(
            "SELECT a.id, a.name, COALESCE(
                (SELECT p.path FROM photos p WHERE p.path = a.cover_photo_path AND p.trashed_at IS NULL AND p.archived_at IS NULL),
                (SELECT p.path FROM album_photos ap JOIN photos p ON ap.photo_path = p.path WHERE ap.album_id = a.id AND p.trashed_at IS NULL AND p.archived_at IS NULL LIMIT 1)
             ) as valid_cover
             FROM albums a
             WHERE valid_cover IS NOT NULL
             ORDER BY RANDOM() LIMIT 1",
            [],
            |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "cover_photo_path": r.get::<_, String>(2)?
                }))
            },
        )
        .ok();

    let spotlight_day: Option<Vec<serde_json::Value>> = conn
        .query_row(
            "SELECT strftime('%Y-%m-%d', date_taken) as day
             FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken >= '2000-01-01'
             GROUP BY day
             HAVING COUNT(*) >= 3
             ORDER BY RANDOM() LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|day_str| {
            let mut stmt = conn
                .prepare(
                    "SELECT path, file_type, date_taken, size, width, height, hash
                     FROM photos
                     WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken LIKE ?
                     ORDER BY date_taken ASC",
                )
                .ok()?;
            let pat = format!("{}%", day_str);
            let list: Vec<serde_json::Value> = stmt
                .query_map([pat], |r| {
                    Ok(serde_json::json!({
                        "file_path": r.get::<_, String>(0)?,
                        "file_type": r.get::<_, Option<String>>(1)?,
                        "date_taken": r.get::<_, Option<String>>(2)?,
                        "size": r.get::<_, Option<i64>>(3)?,
                        "width": r.get::<_, Option<i64>>(4)?,
                        "height": r.get::<_, Option<i64>>(5)?,
                        "phash": r.get::<_, Option<String>>(6)?
                    }))
                })
                .ok()?
                .filter_map(Result::ok)
                .collect();
            if list.is_empty() {
                None
            } else {
                Some(list)
            }
        });

    let me_id: i64 = conn
        .query_row("SELECT id FROM people WHERE name = 'Me' COLLATE NOCASE", [], |r| r.get(0))
        .ok()
        .or_else(|| {
            conn.query_row(
                "SELECT p.id FROM people p
                 JOIN faces f ON f.person_id = p.id
                 JOIN photos ph ON ph.path = f.photo_path
                 WHERE ph.trashed_at IS NULL AND ph.archived_at IS NULL
                 GROUP BY p.id
                 ORDER BY COUNT(*) DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok()
        })
        .unwrap_or(-1);

    let mut people_spotlight = serde_json::Value::Null;
    if me_id != -1 {
        let person_row = conn
            .query_row(
                "SELECT p.id, p.name, p.cover_face_id,
                        (SELECT COUNT(*) FROM faces f1 JOIN faces f2 ON f1.photo_path = f2.photo_path
                         JOIN photos ph1 ON ph1.path = f1.photo_path
                         WHERE f1.person_id = p.id AND f2.person_id = ? AND ph1.trashed_at IS NULL AND ph1.archived_at IS NULL) as shared_count,
                        COUNT(f.id) as total_count
                 FROM people p
                 JOIN faces f ON f.person_id = p.id
                 JOIN photos ph ON ph.path = f.photo_path
                 WHERE p.id != ? AND p.name IS NOT NULL AND p.name NOT LIKE 'Person %'
                   AND ph.trashed_at IS NULL AND ph.archived_at IS NULL
                 GROUP BY p.id
                 HAVING COUNT(f.id) >= 3 AND shared_count > 0
                 ORDER BY RANDOM() LIMIT 1",
                params![me_id, me_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .ok()
            .or_else(|| {
                conn.query_row(
                    "SELECT p.id, p.name, p.cover_face_id, 0 as shared_count, COUNT(f.id) as total_count
                     FROM people p
                     JOIN faces f ON f.person_id = p.id
                     JOIN photos ph ON ph.path = f.photo_path
                     WHERE p.id != ? AND p.name IS NOT NULL AND p.name NOT LIKE 'Person %'
                       AND ph.trashed_at IS NULL AND ph.archived_at IS NULL
                     GROUP BY p.id
                     HAVING COUNT(f.id) >= 3
                     ORDER BY RANDOM() LIMIT 1",
                    [me_id],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, i64>(4)?,
                        ))
                    },
                )
                .ok()
            });

        if let Some((pid, pname, mut pcover, pshared, ptotal)) = person_row {
            if let Some(cov_id) = pcover {
                let valid = conn
                    .query_row(
                        "SELECT f.id FROM faces f JOIN photos ph ON ph.path = f.photo_path
                         WHERE f.id = ? AND ph.trashed_at IS NULL AND ph.archived_at IS NULL",
                        [cov_id],
                        |r| r.get::<_, i64>(0),
                    )
                    .is_ok();
                if !valid {
                    pcover = conn
                        .query_row(
                            "SELECT f.id FROM faces f JOIN photos ph ON ph.path = f.photo_path
                             WHERE f.person_id = ? AND ph.trashed_at IS NULL AND ph.archived_at IS NULL LIMIT 1",
                            [pid],
                            |r| r.get::<_, i64>(0),
                        )
                        .ok();
                }
            }

            let person_photos: Vec<serde_json::Value> = conn
                .prepare(
                    "SELECT ph.path, ph.date_taken, ph.file_type
                     FROM photos ph JOIN faces f ON f.photo_path = ph.path
                     WHERE f.person_id = ? AND ph.trashed_at IS NULL AND ph.archived_at IS NULL
                     ORDER BY RANDOM() LIMIT 10",
                )
                .ok()
                .map(|mut s| {
                    s.query_map([pid], |r| {
                        Ok(serde_json::json!({
                            "file_path": r.get::<_, String>(0)?,
                            "date_taken": r.get::<_, Option<String>>(1)?,
                            "file_type": r.get::<_, Option<String>>(2)?
                        }))
                    })
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .collect()
                })
                .unwrap_or_default();

            let shared_photos: Vec<serde_json::Value> = conn
                .prepare(
                    "SELECT ph.path, ph.date_taken, ph.file_type
                     FROM photos ph
                     JOIN faces f1 ON f1.photo_path = ph.path
                     JOIN faces f2 ON f2.photo_path = ph.path
                     WHERE f1.person_id = ? AND f2.person_id = ? AND ph.trashed_at IS NULL AND ph.archived_at IS NULL
                     ORDER BY RANDOM() LIMIT 10",
                )
                .ok()
                .map(|mut s| {
                    s.query_map(params![pid, me_id], |r| {
                        Ok(serde_json::json!({
                            "file_path": r.get::<_, String>(0)?,
                            "date_taken": r.get::<_, Option<String>>(1)?,
                            "file_type": r.get::<_, Option<String>>(2)?
                        }))
                    })
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .collect()
                })
                .unwrap_or_default();

            people_spotlight = serde_json::json!({
                "person": {
                    "id": pid,
                    "name": pname,
                    "cover_face_id": pcover,
                    "shared_count": pshared,
                    "total_count": ptotal
                },
                "person_photos": person_photos,
                "shared_photos": shared_photos
            });
        }
    }

    let mut curated = serde_json::json!({
        "featured_moment": featured_moment,
        "featured_video": featured_video,
        "album_pick": album_pick,
        "spotlight_day": spotlight_day,
    });
    if !people_spotlight.is_null() {
        curated["people_spotlight"] = people_spotlight;
    }

    Json(serde_json::json!({ "success": true, "curated": curated })).into_response()
}

pub async fn api_memories_on_this_day(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let today_mm_dd = Local::now().format("%m-%d").to_string();
    let mut stmt = match conn.prepare(
        "SELECT path, file_type, date_taken, size, width, height, hash
         FROM photos
         WHERE substr(date_taken, 6, 5) = ? AND trashed_at IS NULL AND archived_at IS NULL
         ORDER BY date_taken DESC",
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let mut results: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
    if let Ok(rows) = stmt.query_map([&today_mm_dd], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    }) {
        for item in rows.filter_map(Result::ok) {
            if let Some(ref dt) = item.2 {
                if dt.len() >= 4 {
                    let yr = dt[..4].to_string();
                    results.entry(yr).or_default().push(serde_json::json!({
                        "file_path": item.0,
                        "file_type": item.1,
                        "date_taken": item.2,
                        "size": item.3,
                        "width": item.4,
                        "height": item.5,
                        "phash": item.6
                    }));
                }
            }
        }
    }

    Json(results).into_response()
}

pub async fn api_memories_welcome(State(state): State<AppState>) -> impl IntoResponse {
    if let Some((body, ctype)) = state.get_cached_api("/api/memories/welcome", 300) {
        return ([(header::CONTENT_TYPE, ctype)], body).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut valid_photos: Vec<String> = Vec::new();

    // 1. Try hero_image_tags setting
    if let Ok(tag_val) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'hero_image_tags'",
        [],
        |r| r.get::<_, String>(0),
    ) {
        let tags: Vec<String> = tag_val
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        if !tags.is_empty() {
            let cond = vec!["ai_tags LIKE ?"; tags.len()].join(" OR ");
            let sql = format!(
                "SELECT path FROM photos
                 WHERE trashed_at IS NULL AND archived_at IS NULL
                   AND path NOT IN (SELECT photo_path FROM faces)
                   AND ({})
                 ORDER BY RANDOM() LIMIT 50",
                cond
            );
            let params_vec: Vec<String> = tags.iter().map(|t| format!("%{}%", t)).collect();
            let refs: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
            if let Ok(mut stmt) = conn.prepare(&sql) {
                if let Ok(rows) = stmt.query_map(refs.as_slice(), |r| r.get::<_, String>(0)) {
                    valid_photos.extend(rows.filter_map(Result::ok));
                }
            }
        }
    }

    // 2. Try hero_album_id setting
    if valid_photos.is_empty() {
        if let Ok(album_id) = conn.query_row(
            "SELECT value FROM settings WHERE key = 'hero_album_id'",
            [],
            |r| r.get::<_, String>(0),
        ) {
            if !album_id.trim().is_empty() {
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT p.path FROM photos p
                     JOIN album_photos ap ON p.path = ap.photo_path
                     WHERE ap.album_id = ? AND p.trashed_at IS NULL AND p.archived_at IS NULL
                       AND p.path NOT IN (SELECT photo_path FROM faces)
                     ORDER BY RANDOM() LIMIT 50",
                ) {
                    if let Ok(rows) = stmt.query_map([album_id], |r| r.get::<_, String>(0)) {
                        valid_photos.extend(rows.filter_map(Result::ok));
                    }
                }
            }
        }
    }

    // 3. Overrides whitelist/blacklist + hero_cache + scenic candidates
    if valid_photos.is_empty() {
        let overrides = state.load_hero_overrides();
        let blacklist: HashSet<String> = overrides.blacklist.into_iter().collect();

        if !overrides.whitelist.is_empty() {
            let ph = vec!["?"; overrides.whitelist.len()].join(",");
            let sql = format!(
                "SELECT path FROM photos WHERE trashed_at IS NULL AND archived_at IS NULL AND path IN ({})",
                ph
            );
            let refs: Vec<&dyn rusqlite::ToSql> = overrides
                .whitelist
                .iter()
                .map(|s| s as &dyn rusqlite::ToSql)
                .collect();
            if let Ok(mut stmt) = conn.prepare(&sql) {
                if let Ok(rows) = stmt.query_map(refs.as_slice(), |r| r.get::<_, String>(0)) {
                    valid_photos.extend(rows.filter_map(Result::ok));
                }
            }
        }

        let mut candidates: Vec<String> = Vec::new();
        if valid_photos.len() < 50 {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT file_path FROM (
                    SELECT path as file_path FROM photos
                    WHERE trashed_at IS NULL AND archived_at IS NULL
                      AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
                      AND width > height
                      AND path NOT IN (SELECT photo_path FROM faces)
                    ORDER BY date_taken DESC LIMIT 1000
                 ) ORDER BY RANDOM() LIMIT 300",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                    candidates.extend(rows.filter_map(Result::ok));
                }
            }

            let mut dirty = false;
            for c_path in &candidates {
                if blacklist.contains(c_path) || valid_photos.contains(c_path) {
                    continue;
                }
                let cached = state.hero_cache.read().unwrap().get(c_path).copied();
                let is_scenic = match cached {
                    Some(v) => v,
                    None => {
                        if let Some(res) = ai::check_hero_scene(&state, Path::new(c_path)) {
                            state.hero_cache.write().unwrap().insert(c_path.clone(), res);
                            dirty = true;
                            res
                        } else {
                            continue;
                        }
                    }
                };
                if is_scenic {
                    valid_photos.push(c_path.clone());
                    if valid_photos.len() >= 50 {
                        break;
                    }
                }
            }
            if dirty {
                state.save_hero_cache();
            }

            if valid_photos.len() < 5 {
                for c_path in candidates {
                    if !valid_photos.contains(&c_path) && !blacklist.contains(&c_path) {
                        valid_photos.push(c_path);
                    }
                    if valid_photos.len() >= 50 {
                        break;
                    }
                }
            }
        }
    }

    let mut meta_map: HashMap<String, (Option<String>, Option<String>, Vec<String>)> = HashMap::new();
    if !valid_photos.is_empty() {
        let ph = vec!["?"; valid_photos.len()].join(",");
        let sql = format!(
            "SELECT path, date_taken, place_name, ai_tags FROM photos WHERE path IN ({})",
            ph
        );
        let refs: Vec<&dyn rusqlite::ToSql> = valid_photos.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        if let Ok(mut stmt) = conn.prepare(&sql) {
            if let Ok(rows) = stmt.query_map(refs.as_slice(), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            }) {
                for (p, p_date, p_loc, p_tags) in rows.filter_map(Result::ok) {
                    let clean_loc = p_loc.and_then(|s| {
                        let t = s.trim().to_string();
                        if t.is_empty()
                            || matches!(
                                t.to_lowercase().as_str(),
                                "unknown location" | "unknown" | "coordinates 0,0 error" | "none"
                            )
                        {
                            None
                        } else {
                            Some(t)
                        }
                    });

                    let clean_date = p_date.and_then(|s| {
                        let t = s.trim().to_string();
                        if t.len() >= 4 {
                            if let Ok(yr) = t[..4].parse::<i32>() {
                                if (1995..=2100).contains(&yr) {
                                    return Some(t);
                                }
                            }
                        }
                        None
                    });

                    let tags_list = match p_tags {
                        Some(ts) if ts.trim().starts_with('[') => {
                            serde_json::from_str::<Vec<String>>(&ts).unwrap_or_default()
                        }
                        Some(ts) => ts
                            .split(',')
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect(),
                        None => Vec::new(),
                    };

                    meta_map.insert(p, (clean_date, clean_loc, tags_list));
                }
            }
        }
    }

    let photos_out: Vec<serde_json::Value> = valid_photos
        .into_iter()
        .map(|p| {
            let safe_path = p.replace('\\', "/");
            let encoded = percent_encode_path(&safe_path);
            let url = format!("/api/photo/file/{}", encoded);
            let meta = meta_map.get(&p);
            serde_json::json!({
                "url": url,
                "path": p,
                "date": meta.and_then(|m| m.0.clone()),
                "location": meta.and_then(|m| m.1.clone()),
                "ai_tags": meta.map(|m| m.2.clone()).unwrap_or_default()
            })
        })
        .collect();

    let payload = serde_json::json!({ "photos": photos_out });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        state.store_cached_api(
            "/api/memories/welcome".to_string(),
            bytes.clone(),
            "application/json".to_string(),
        );
        return ([(header::CONTENT_TYPE, "application/json")], bytes).into_response();
    }
    Json(payload).into_response()
}

fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

pub async fn api_memories_collections(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut collections: Vec<serde_json::Value> = Vec::new();

    if let Ok(r) = conn.query_row(
        "SELECT path, file_type, date_taken FROM photos
         WHERE trashed_at IS NULL AND archived_at IS NULL AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
         ORDER BY RANDOM() LIMIT 1",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)),
    ) {
        collections.push(serde_json::json!({
            "type": "featured_moment",
            "title": "Featured Moment",
            "subtitle": "A trip down memory lane",
            "cover_photo": r.0,
            "photos": [{ "file_path": r.0, "file_type": r.1, "date_taken": r.2 }]
        }));
    }

    if let Ok(r) = conn.query_row(
        "SELECT path, file_type, date_taken FROM photos
         WHERE trashed_at IS NULL AND archived_at IS NULL AND UPPER(file_type) IN ('MP4', 'MOV', 'AVI', 'MKV', 'WEBM')
         ORDER BY RANDOM() LIMIT 1",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)),
    ) {
        collections.push(serde_json::json!({
            "type": "featured_video",
            "title": "Featured Video",
            "subtitle": "Press play to relive",
            "cover_photo": r.0,
            "photos": [{ "file_path": r.0, "file_type": r.1, "date_taken": r.2 }]
        }));
    }

    if let Ok((album_id, album_name)) = conn.query_row(
        "SELECT a.id, a.name FROM albums a
         JOIN album_photos ap ON a.id = ap.album_id
         JOIN photos p ON ap.photo_path = p.path
         WHERE p.trashed_at IS NULL AND p.archived_at IS NULL
         GROUP BY a.id
         ORDER BY RANDOM() LIMIT 1",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ) {
        let album_photos: Vec<serde_json::Value> = conn
            .prepare(
                "SELECT p.path, p.file_type, p.date_taken FROM photos p
                 JOIN album_photos ap ON p.path = ap.photo_path
                 WHERE ap.album_id = ? AND p.trashed_at IS NULL AND p.archived_at IS NULL
                 LIMIT 15",
            )
            .ok()
            .map(|mut s| {
                s.query_map([album_id], |r| {
                    Ok(serde_json::json!({
                        "file_path": r.get::<_, String>(0)?,
                        "file_type": r.get::<_, Option<String>>(1)?,
                        "date_taken": r.get::<_, Option<String>>(2)?
                    }))
                })
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
            })
            .unwrap_or_default();

        if !album_photos.is_empty() {
            let preferred_cov: Option<String> = conn
                .query_row("SELECT cover_photo_path FROM albums WHERE id = ?", [album_id], |r| r.get(0))
                .unwrap_or(None);
            let mut cover_photo = None;
            if let Some(ref cov) = preferred_cov {
                if conn
                    .query_row(
                        "SELECT path FROM photos WHERE path = ? AND trashed_at IS NULL AND archived_at IS NULL",
                        [cov],
                        |r| r.get::<_, String>(0),
                    )
                    .is_ok()
                {
                    cover_photo = Some(cov.clone());
                }
            }
            let cover = cover_photo.unwrap_or_else(|| {
                album_photos[0]
                    .get("file_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            });

            collections.push(serde_json::json!({
                "type": "album_pick",
                "title": album_name,
                "subtitle": "From your albums",
                "cover_photo": cover,
                "photos": album_photos,
                "album_id": album_id
            }));
        }
    }

    if let Ok(day_str) = conn.query_row(
        "SELECT strftime('%Y-%m-%d', date_taken) as day FROM photos
         WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken >= '2000-01-01'
         GROUP BY day HAVING COUNT(*) >= 3
         ORDER BY RANDOM() LIMIT 1",
        [],
        |r| r.get::<_, String>(0),
    ) {
        let spotlight: Vec<serde_json::Value> = conn
            .prepare(
                "SELECT path, file_type, date_taken FROM photos
                 WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken LIKE ?
                 ORDER BY date_taken ASC LIMIT 15",
            )
            .ok()
            .map(|mut s| {
                s.query_map([format!("{}%", day_str)], |r| {
                    Ok(serde_json::json!({
                        "file_path": r.get::<_, String>(0)?,
                        "file_type": r.get::<_, Option<String>>(1)?,
                        "date_taken": r.get::<_, Option<String>>(2)?
                    }))
                })
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
            })
            .unwrap_or_default();

        if !spotlight.is_empty() {
            let formatted_date = NaiveDate::parse_from_str(&day_str, "%Y-%m-%d")
                .map(|d| d.format("%d %b %Y").to_string())
                .unwrap_or(day_str);
            let cover = spotlight[0]
                .get("file_path")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            collections.push(serde_json::json!({
                "type": "spotlight_day",
                "title": "Spotlight on a Day",
                "subtitle": formatted_date,
                "cover_photo": cover,
                "photos": spotlight
            }));
        }
    }

    let now = Local::now();
    let month = now.month();
    let (m1, m2, m3, season_name) = match month {
        12 | 1 | 2 => ("12", "01", "02", "Winter"),
        3 | 4 | 5 => ("03", "04", "05", "Spring"),
        6 | 7 | 8 => ("06", "07", "08", "Summer"),
        _ => ("09", "10", "11", "Autumn"),
    };

    let seasonal: Vec<serde_json::Value> = conn
        .prepare(
            "SELECT path, file_type, date_taken FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL
               AND substr(date_taken, 6, 2) IN (?, ?, ?)
               AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG')
             ORDER BY RANDOM() LIMIT 15",
        )
        .ok()
        .map(|mut s| {
            s.query_map(params![m1, m2, m3], |r| {
                Ok(serde_json::json!({
                    "file_path": r.get::<_, String>(0)?,
                    "file_type": r.get::<_, Option<String>>(1)?,
                    "date_taken": r.get::<_, Option<String>>(2)?
                }))
            })
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect()
        })
        .unwrap_or_default();

    if !seasonal.is_empty() {
        collections.push(serde_json::json!({
            "type": "seasonal",
            "title": format!("{} Vibes", season_name),
            "subtitle": "Memories from this season",
            "cover_photo": seasonal[0]["file_path"],
            "photos": seasonal
        }));
    }

    let (prev_year, prev_month_num) = if month == 1 {
        (now.year() - 1, 12u32)
    } else {
        (now.year(), month - 1)
    };
    let prev_month_str = format!("{:04}-{:02}", prev_year, prev_month_num);
    let prev_month_name = crate::db::dates::MONTH_NAMES[(prev_month_num - 1) as usize];

    let best_of: Vec<serde_json::Value> = conn
        .prepare(
            "SELECT path, file_type, date_taken FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken LIKE ?
             ORDER BY RANDOM() LIMIT 15",
        )
        .ok()
        .map(|mut s| {
            s.query_map([format!("{}%", prev_month_str)], |r| {
                Ok(serde_json::json!({
                    "file_path": r.get::<_, String>(0)?,
                    "file_type": r.get::<_, Option<String>>(1)?,
                    "date_taken": r.get::<_, Option<String>>(2)?
                }))
            })
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect()
        })
        .unwrap_or_default();

    if !best_of.is_empty() {
        collections.push(serde_json::json!({
            "type": "best_of_month",
            "title": format!("Best of {}", prev_month_name),
            "subtitle": "Highlights from last month",
            "cover_photo": best_of[0]["file_path"],
            "photos": best_of
        }));
    }

    if let Ok((pid, pname)) = conn.query_row(
        "SELECT p.id, p.name FROM people p
         JOIN faces f ON f.person_id = p.id
         JOIN photos ph ON ph.path = f.photo_path
         WHERE p.name IS NOT NULL AND p.name NOT LIKE 'Person %' AND p.name != 'Me'
           AND ph.trashed_at IS NULL AND ph.archived_at IS NULL
         GROUP BY p.id HAVING COUNT(f.id) >= 3
         ORDER BY RANDOM() LIMIT 1",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ) {
        let p_photos: Vec<serde_json::Value> = conn
            .prepare(
                "SELECT ph.path, ph.file_type, ph.date_taken FROM photos ph
                 JOIN faces f ON f.photo_path = ph.path
                 WHERE f.person_id = ? AND ph.trashed_at IS NULL AND ph.archived_at IS NULL
                 ORDER BY RANDOM() LIMIT 15",
            )
            .ok()
            .map(|mut s| {
                s.query_map([pid], |r| {
                    Ok(serde_json::json!({
                        "file_path": r.get::<_, String>(0)?,
                        "file_type": r.get::<_, Option<String>>(1)?,
                        "date_taken": r.get::<_, Option<String>>(2)?
                    }))
                })
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
            })
            .unwrap_or_default();

        if !p_photos.is_empty() {
            collections.push(serde_json::json!({
                "type": "with_person",
                "title": format!("With {}", pname),
                "subtitle": "Moments together",
                "cover_photo": p_photos[0]["file_path"],
                "photos": p_photos
            }));
        }
    }

    if let Ok(year_str) = conn.query_row(
        "SELECT substr(date_taken, 1, 4) as year FROM photos
         WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken IS NOT NULL
           AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
           AND ai_tags IS NOT NULL
           AND (ai_tags LIKE '%flower%' OR ai_tags LIKE '%plant%' OR ai_tags LIKE '%tree%' OR ai_tags LIKE '%forest%' OR ai_tags LIKE '%landscape%' OR ai_tags LIKE '%nature%')
           AND ai_tags NOT LIKE '%cat%' AND ai_tags NOT LIKE '%dog%' AND ai_tags NOT LIKE '%pet%' AND ai_tags NOT LIKE '%bird%' AND ai_tags NOT LIKE '%fish%' AND ai_tags NOT LIKE '%horse%' AND ai_tags NOT LIKE '%wild animal%' AND ai_tags NOT LIKE '%animal%'
           AND ai_tags NOT LIKE '%selfie%' AND ai_tags NOT LIKE '%group photo%' AND ai_tags NOT LIKE '%portrait%' AND ai_tags NOT LIKE '%child%' AND ai_tags NOT LIKE '%baby%' AND ai_tags NOT LIKE '%person%' AND ai_tags NOT LIKE '%people%' AND ai_tags NOT LIKE '%man%' AND ai_tags NOT LIKE '%woman%' AND ai_tags NOT LIKE '%human%'
           AND path NOT IN (SELECT photo_path FROM faces)
         GROUP BY year HAVING COUNT(*) >= 1
         ORDER BY RANDOM() LIMIT 1",
        [],
        |r| r.get::<_, String>(0),
    ) {
        let flora: Vec<serde_json::Value> = conn
            .prepare(
                "SELECT path, file_type, date_taken FROM photos
                 WHERE trashed_at IS NULL AND archived_at IS NULL AND date_taken LIKE ?
                   AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
                   AND ai_tags IS NOT NULL
                   AND (ai_tags LIKE '%flower%' OR ai_tags LIKE '%plant%' OR ai_tags LIKE '%tree%' OR ai_tags LIKE '%forest%' OR ai_tags LIKE '%landscape%' OR ai_tags LIKE '%nature%')
                   AND ai_tags NOT LIKE '%cat%' AND ai_tags NOT LIKE '%dog%' AND ai_tags NOT LIKE '%pet%' AND ai_tags NOT LIKE '%bird%' AND ai_tags NOT LIKE '%fish%' AND ai_tags NOT LIKE '%horse%' AND ai_tags NOT LIKE '%wild animal%' AND ai_tags NOT LIKE '%animal%'
                   AND ai_tags NOT LIKE '%selfie%' AND ai_tags NOT LIKE '%group photo%' AND ai_tags NOT LIKE '%portrait%' AND ai_tags NOT LIKE '%child%' AND ai_tags NOT LIKE '%baby%' AND ai_tags NOT LIKE '%person%' AND ai_tags NOT LIKE '%people%' AND ai_tags NOT LIKE '%man%' AND ai_tags NOT LIKE '%woman%' AND ai_tags NOT LIKE '%human%'
                   AND path NOT IN (SELECT photo_path FROM faces)
                 ORDER BY RANDOM() LIMIT 15",
            )
            .ok()
            .map(|mut s| {
                s.query_map([format!("{}%", year_str)], |r| {
                    Ok(serde_json::json!({
                        "file_path": r.get::<_, String>(0)?,
                        "file_type": r.get::<_, Option<String>>(1)?,
                        "date_taken": r.get::<_, Option<String>>(2)?
                    }))
                })
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
            })
            .unwrap_or_default();

        if !flora.is_empty() {
            collections.push(serde_json::json!({
                "type": "natures_bouquet",
                "title": "Nature's Bouquet",
                "subtitle": year_str,
                "cover_photo": flora[0]["file_path"],
                "photos": flora
            }));
        }
    }

    // Shuffle collections randomly
    let mut rng = rand::thread_rng();
    collections.shuffle(&mut rng);

    // Prepend On This Day first (matching Python's collections.insert(0, ...) or included)
    let today_mm_dd = now.format("%m-%d").to_string();
    let otd: Vec<(String, Option<String>, Option<String>)> = conn
        .prepare(
            "SELECT path, file_type, date_taken FROM photos
             WHERE substr(date_taken, 6, 5) = ? AND trashed_at IS NULL AND archived_at IS NULL
             ORDER BY date_taken DESC LIMIT 10",
        )
        .ok()
        .map(|mut s| {
            s.query_map([&today_mm_dd], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default();

    if !otd.is_empty() {
        let mut years: Vec<String> = otd
            .iter()
            .filter_map(|(_, _, d)| d.as_ref().and_then(|s| s.get(..4)).map(|y| y.to_string()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        years.sort();
        let subtitle = if years.len() > 3 {
            format!("{} - {}", years.first().unwrap(), years.last().unwrap())
        } else if !years.is_empty() {
            years.join(", ")
        } else {
            "Past Years".to_string()
        };
        let otd_card = serde_json::json!({
            "type": "on_this_day",
            "title": "On This Day",
            "subtitle": subtitle,
            "cover_photo": otd[0].0,
            "photos": otd.into_iter().map(|(p, ft, dt)| serde_json::json!({
                "file_path": p,
                "file_type": ft,
                "date_taken": dt
            })).collect::<Vec<_>>()
        });
        collections.insert(0, otd_card);
    }

    Json(serde_json::json!({ "success": true, "collections": collections })).into_response()
}

#[derive(Deserialize)]
pub struct HeroBlacklistPayload {
    pub path: Option<String>,
}

pub async fn api_hero_blacklist(
    State(state): State<AppState>,
    Json(payload): Json<HeroBlacklistPayload>,
) -> impl IntoResponse {
    let Some(path) = payload.path else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "path required" }))).into_response();
    };
    let mut ov = state.load_hero_overrides();
    if !ov.blacklist.contains(&path) {
        ov.blacklist.push(path);
        state.save_hero_overrides(&ov);
    }
    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

pub async fn api_hero_scan_more(State(state): State<AppState>) -> impl IntoResponse {
    let candidates: Vec<String> = {
        let Ok(conn) = state.db_pool.get() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        conn.prepare(
            "SELECT file_path FROM (
                SELECT path as file_path FROM photos
                WHERE trashed_at IS NULL AND archived_at IS NULL
                  AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
                  AND width > height
                  AND path NOT IN (SELECT photo_path FROM faces)
                ORDER BY date_taken DESC LIMIT 1000
             ) ORDER BY RANDOM() LIMIT 200",
        )
        .ok()
        .map(|mut s| {
            s.query_map([], |r| r.get::<_, String>(0))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default()
    };

    let ov = state.load_hero_overrides();
    let blacklist: HashSet<String> = ov.blacklist.into_iter().collect();

    let added = tokio::task::spawn_blocking(move || {
        let mut added = 0usize;
        for path in candidates {
            if blacklist.contains(&path) {
                continue;
            }
            if state.hero_cache.read().unwrap().contains_key(&path) {
                continue;
            }
            if let Some(is_scenic) = ai::check_hero_scene(&state, Path::new(&path)) {
                state.hero_cache.write().unwrap().insert(path, is_scenic);
                if is_scenic {
                    added += 1;
                }
                if added >= 50 {
                    break;
                }
            }
        }
        state.save_hero_cache();
        state.clear_api_cache();
        added
    })
    .await
    .unwrap_or(0);

    Json(serde_json::json!({ "success": true, "added": added })).into_response()
}
