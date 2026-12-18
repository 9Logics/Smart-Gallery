use std::collections::HashMap;
use rusqlite::{params, Connection, Result, Row};
use crate::db::dates::{build_date_sql, parse_smart_dates};
use crate::db::models::{Album, Person, Photo};

pub fn parse_full_address(g_place: Option<String>) -> Option<String> {
    let raw = g_place?;
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
        if let Some(dn) = val.get("display_name").and_then(|v| v.as_str()) {
            return Some(dn.to_string());
        }
    }
    Some(raw)
}

pub fn map_photo_row(row: &Row) -> Result<Photo> {
    let fav_int: i64 = row.get::<_, Option<i64>>(13)?.unwrap_or(0);
    let g_place: Option<String> = row.get(24).unwrap_or(None);
    let is_strict: Option<bool> = match row.get::<_, Option<i64>>(25) {
        Ok(Some(v)) => Some(v != 0),
        _ => None,
    };

    Ok(Photo {
        path: row.get(0)?,
        filename: row.get(1)?,
        date_taken: row.get(2)?,
        width: row.get(3)?,
        height: row.get(4)?,
        size: row.get(5)?,
        file_type: row.get(6)?,
        latitude: row.get(7)?,
        longitude: row.get(8)?,
        place_name: row.get(9)?,
        hash: row.get(10)?,
        trashed_at: row.get(11)?,
        archived_at: row.get(12)?,
        is_favorite: fav_int != 0,
        camera_make: row.get(14)?,
        camera_model: row.get(15)?,
        f_stop: row.get(16)?,
        exposure_time: row.get(17)?,
        focal_length: row.get(18)?,
        iso: row.get(19)?,
        duration: row.get(20)?,
        fps: row.get(21)?,
        video_codec: row.get(22)?,
        ai_tags: row.get(23)?,
        full_address: parse_full_address(g_place),
        is_strict_match: is_strict,
    })
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?")?;
    let mut rows = stmt.query([key])?;
    if let Some(row) = rows.next()? {
        Ok(Some(row.get(0)?))
    } else {
        Ok(None)
    }
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_photo_by_path(conn: &Connection, path: &str) -> Result<Option<Photo>> {
    let mut stmt = conn.prepare(
        "SELECT p.path, p.filename, p.date_taken, p.width, p.height, p.size, p.file_type,
                p.latitude, p.longitude, p.place_name, p.hash, p.trashed_at, p.archived_at,
                p.is_favorite, p.camera_make, p.camera_model, p.f_stop, p.exposure_time,
                p.focal_length, p.iso, p.duration, p.fps, p.video_codec, p.ai_tags,
                g.place_name as g_place, 1 as is_strict
         FROM photos p
         LEFT JOIN geocoding_cache g ON ROUND(p.latitude, 3) = g.lat_rounded AND ROUND(p.longitude, 3) = g.lon_rounded
         WHERE p.path = ?",
    )?;
    let mut rows = stmt.query([path])?;
    if let Some(row) = rows.next()? {
        Ok(Some(map_photo_row(row)?))
    } else {
        Ok(None)
    }
}

fn is_truthy(map: &HashMap<String, String>, key: &str) -> bool {
    map.get(key)
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false)
}

pub fn query_photos_map(conn: &Connection, q: &HashMap<String, String>) -> Result<Vec<Photo>> {
    let search_query = q.get("search").map(|s| s.trim()).unwrap_or("");
    let people_filter = q.get("people").map(|s| s.trim()).unwrap_or("");
    let places_filter = q.get("places").map(|s| s.trim()).unwrap_or("");
    let albums_filter = q.get("albums").map(|s| s.trim()).unwrap_or("");
    let types_filter = q.get("types").map(|s| s.trim()).unwrap_or("");
    let date_query = q.get("date_query").map(|s| s.trim()).unwrap_or("");
    let sort_by = q.get("sort").map(|s| s.as_str()).unwrap_or("date_desc");

    let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    let mut strict_case = String::from("NULL");

    if !search_query.is_empty() {
        let search_terms: Vec<&str> = search_query.split_whitespace().collect();
        let mut strict_conds = Vec::new();
        for term in &search_terms {
            strict_conds.push(
                "(p.filename LIKE ? OR p.place_name LIKE ? OR g.place_name LIKE ? OR p.date_taken LIKE ? OR p.ai_tags LIKE ? OR p.path IN (SELECT f.photo_path FROM faces f JOIN people pe ON f.person_id = pe.id WHERE pe.name LIKE ?))"
            );
            let tp = format!("%{}%", term);
            for _ in 0..6 {
                params.push(Box::new(tp.clone()));
            }
        }
        strict_case = format!("CASE WHEN ({}) THEN 1 ELSE 0 END", strict_conds.join(" AND "));
    }

    let mut query = format!(
        "SELECT DISTINCT p.path, p.filename, p.date_taken, p.width, p.height, p.size, p.file_type,
                p.latitude, p.longitude, p.place_name, p.hash, p.trashed_at, p.archived_at,
                p.is_favorite, p.camera_make, p.camera_model, p.f_stop, p.exposure_time,
                p.focal_length, p.iso, p.duration, p.fps, p.video_codec, p.ai_tags,
                g.place_name as g_place, {} as is_strict
         FROM photos p
         LEFT JOIN geocoding_cache g ON ROUND(p.latitude, 3) = g.lat_rounded AND ROUND(p.longitude, 3) = g.lon_rounded",
        strict_case
    );

    let mut joins: Vec<String> = Vec::new();
    let mut where_clauses: Vec<String> = Vec::new();

    let show_trashed = is_truthy(q, "trashed");
    let show_archived = is_truthy(q, "archived");
    let show_favorites = is_truthy(q, "favorites") || is_truthy(q, "favorite_only");

    if show_trashed {
        where_clauses.push("p.trashed_at IS NOT NULL".to_string());
    } else {
        where_clauses.push("p.trashed_at IS NULL".to_string());
        if show_archived {
            where_clauses.push("p.archived_at IS NOT NULL".to_string());
        } else if albums_filter.is_empty() && !show_favorites {
            where_clauses.push("p.archived_at IS NULL".to_string());
        }
    }

    if show_favorites {
        where_clauses.push("p.is_favorite = 1".to_string());
    }

    // People intersection filter
    let mut people_ids: Vec<i64> = people_filter
        .split(',')
        .filter_map(|s| s.trim().parse::<i64>().ok())
        .collect();
    if let Some(pid_single) = q.get("person_id").and_then(|s| s.trim().parse::<i64>().ok()) {
        people_ids.push(pid_single);
    }
    for (i, pid) in people_ids.iter().enumerate() {
        let alias = format!("f{}", i);
        joins.push(format!(
            "JOIN faces {} ON p.path = {}.photo_path AND {}.person_id = ?",
            alias, alias, alias
        ));
        params.push(Box::new(*pid));
    }

    // Albums intersection filter
    let mut album_ids: Vec<i64> = albums_filter
        .split(',')
        .filter_map(|s| s.trim().parse::<i64>().ok())
        .collect();
    if let Some(aid_single) = q.get("album_id").and_then(|s| s.trim().parse::<i64>().ok()) {
        album_ids.push(aid_single);
    }
    for (i, aid) in album_ids.iter().enumerate() {
        let alias = format!("ap{}", i);
        joins.push(format!(
            "JOIN album_photos {} ON p.path = {}.photo_path AND {}.album_id = ?",
            alias, alias, alias
        ));
        params.push(Box::new(*aid));
    }

    // Places OR filter
    let mut places_list: Vec<String> = places_filter
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(pl) = q.get("place").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        places_list.push(pl.to_string());
    }
    if !places_list.is_empty() {
        let mut or_clauses = Vec::new();
        for pl in places_list {
            or_clauses.push("p.place_name LIKE ?".to_string());
            params.push(Box::new(format!("%{}%", pl)));
        }
        where_clauses.push(format!("({})", or_clauses.join(" OR ")));
    }

    // File types filter
    if !types_filter.is_empty() {
        let types_list: Vec<String> = types_filter
            .split(',')
            .map(|s| s.trim().to_uppercase())
            .filter(|s| !s.is_empty())
            .collect();
        if !types_list.is_empty() {
            let ph = vec!["?"; types_list.len()].join(",");
            where_clauses.push(format!("UPPER(p.file_type) IN ({})", ph));
            for t in types_list {
                params.push(Box::new(t));
            }
        }
    }

    // Explicit year/month/day params
    if let Some(y) = q.get("year").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        where_clauses.push("strftime('%Y', p.date_taken) = ?".to_string());
        params.push(Box::new(y.to_string()));
    }
    if let Some(m) = q.get("month").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        where_clauses.push("strftime('%m', p.date_taken) = ?".to_string());
        params.push(Box::new(format!("{:0>2}", m)));
    }

    // Smart date_query filter
    if !date_query.is_empty() {
        let mut years = Vec::new();
        let mut months = Vec::new();
        let mut days = Vec::new();
        let mut exact_dates = Vec::new();

        for dq in date_query.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let parsed = parse_smart_dates(dq);
            if let Some(pd) = parsed.into_iter().next() {
                let count = pd.year.is_some() as usize + pd.month.is_some() as usize + pd.day.is_some() as usize;
                if count == 1 {
                    if let Some(y) = pd.year {
                        years.push(y);
                    } else if let Some(m) = pd.month {
                        months.push(m);
                    } else if let Some(d) = pd.day {
                        days.push(d);
                    }
                } else {
                    exact_dates.push(pd);
                }
            }
        }

        let mut combined_conds = Vec::new();
        let mut combined_params: Vec<String> = Vec::new();
        if !years.is_empty() {
            let ph = vec!["?"; years.len()].join(",");
            combined_conds.push(format!("strftime('%Y', p.date_taken) IN ({})", ph));
            combined_params.extend(years);
        }
        if !months.is_empty() {
            let ph = vec!["?"; months.len()].join(",");
            combined_conds.push(format!("strftime('%m', p.date_taken) IN ({})", ph));
            combined_params.extend(months);
        }
        if !days.is_empty() {
            let ph = vec!["?"; days.len()].join(",");
            combined_conds.push(format!("strftime('%d', p.date_taken) IN ({})", ph));
            combined_params.extend(days);
        }
        if !exact_dates.is_empty() {
            let mut exact_or = Vec::new();
            for pd in &exact_dates {
                let (c_opt, p_vec) = build_date_sql(pd, "p");
                if let Some(c) = c_opt {
                    exact_or.push(format!("({})", c));
                    combined_params.extend(p_vec);
                }
            }
            if !exact_or.is_empty() {
                combined_conds.push(format!("({})", exact_or.join(" OR ")));
            }
        }
        if !combined_conds.is_empty() {
            where_clauses.push(format!("({})", combined_conds.join(" AND ")));
            for cp in combined_params {
                params.push(Box::new(cp));
            }
        }
    }

    // Full text + fuzzy search filter
    if !search_query.is_empty() {
        for term in search_query.split_whitespace() {
            where_clauses.push(
                "(p.filename LIKE ? OR p.place_name LIKE ? OR g.place_name LIKE ? OR p.date_taken LIKE ? OR p.ai_tags LIKE ? OR p.path IN (
                    SELECT f.photo_path FROM faces f JOIN people pe ON f.person_id = pe.id WHERE pe.name LIKE ?
                ) OR fuzzy_match(?, p.filename) = 1 OR fuzzy_match(?, p.place_name) = 1 OR fuzzy_match(?, p.ai_tags) = 1 OR p.path IN (
                    SELECT f.photo_path FROM faces f JOIN people pe ON f.person_id = pe.id WHERE fuzzy_match(?, pe.name) = 1
                ))"
                .to_string(),
            );
            let tp = format!("%{}%", term);
            for _ in 0..6 {
                params.push(Box::new(tp.clone()));
            }
            for _ in 0..4 {
                params.push(Box::new(term.to_string()));
            }
        }
    }

    if !joins.is_empty() {
        query.push(' ');
        query.push_str(&joins.join(" "));
    }
    if !where_clauses.is_empty() {
        query.push_str(" WHERE ");
        query.push_str(&where_clauses.join(" AND "));
    }

    match sort_by {
        "date_asc" => query.push_str(" ORDER BY p.date_taken ASC"),
        "size_desc" => query.push_str(" ORDER BY p.size DESC"),
        "size_asc" => query.push_str(" ORDER BY p.size ASC"),
        "type_asc" => query.push_str(" ORDER BY p.file_type ASC, p.date_taken DESC"),
        "name_desc" => query.push_str(" ORDER BY p.filename DESC"),
        "name_asc" => query.push_str(" ORDER BY p.filename ASC"),
        _ => query.push_str(" ORDER BY p.date_taken DESC"),
    }

    if let Some(lim_str) = q.get("limit") {
        if let Ok(lim) = lim_str.parse::<i64>() {
            let off = q
                .get("offset")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            query.push_str(&format!(" LIMIT {} OFFSET {}", lim, off));
        }
    }

    let mut stmt = conn.prepare(&query)?;
    let slice_params: Vec<&dyn rusqlite::ToSql> = params.iter().map(|b| b.as_ref()).collect();
    let rows = stmt.query_map(slice_params.as_slice(), map_photo_row)?;

    let mut photos = Vec::new();
    for photo in rows {
        photos.push(photo?);
    }
    Ok(photos)
}

pub fn toggle_or_set_favorite(conn: &Connection, path: &str, explicit: Option<bool>) -> Result<Option<bool>> {
    let mut stmt = conn.prepare("SELECT is_favorite FROM photos WHERE path = ?")?;
    let mut rows = stmt.query([path])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let current: i64 = row.get::<_, Option<i64>>(0)?.unwrap_or(0);
    let new_val = match explicit {
        Some(v) => if v { 1 } else { 0 },
        None => if current == 0 { 1 } else { 0 },
    };
    conn.execute(
        "UPDATE photos SET is_favorite = ? WHERE path = ?",
        params![new_val, path],
    )?;
    Ok(Some(new_val != 0))
}

pub fn get_albums(conn: &Connection) -> Result<Vec<Album>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.name, a.cover_photo_path,
                COUNT(CASE WHEN UPPER(p.file_type) IN ('MP4', 'MOV', 'M4V', 'HEVC', 'WEBM', 'AVI', 'MKV') THEN 1 END) as video_count,
                COUNT(CASE WHEN p.file_type IS NOT NULL AND UPPER(p.file_type) NOT IN ('MP4', 'MOV', 'M4V', 'HEVC', 'WEBM', 'AVI', 'MKV') THEN 1 END) as image_count,
                COUNT(ap.photo_path) as total_count,
                MAX(p.date_taken) as latest_photo_date
         FROM albums a
         LEFT JOIN album_photos ap ON a.id = ap.album_id
         LEFT JOIN photos p ON ap.photo_path = p.path AND p.trashed_at IS NULL
         GROUP BY a.id
         ORDER BY latest_photo_date IS NULL ASC, latest_photo_date DESC, a.name ASC",
    )?;

    let mut albums = Vec::new();
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, i64>(5)?,
        ))
    })?;

    for item in rows {
        let (id, name, mut cover, video_count, image_count, total_count) = item?;
        if let Some(ref cpath) = cover {
            let trashed: Option<Option<String>> = conn
                .query_row("SELECT trashed_at FROM photos WHERE path = ?", [cpath], |r| r.get(0))
                .ok();
            if let Some(Some(_)) = trashed {
                cover = conn
                    .query_row(
                        "SELECT ap.photo_path FROM album_photos ap JOIN photos p ON ap.photo_path = p.path WHERE ap.album_id = ? AND p.trashed_at IS NULL LIMIT 1",
                        [id],
                        |r| r.get(0),
                    )
                    .ok();
            }
        }
        albums.push(Album {
            id,
            name,
            cover_photo_path: cover,
            video_count,
            image_count,
            total_count,
            photo_count: total_count,
        });
    }
    Ok(albums)
}

pub fn create_album(conn: &Connection, name: &str) -> Result<i64> {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    conn.execute(
        "INSERT INTO albums (name, created_at) VALUES (?, ?)",
        params![name, now],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn add_photos_to_album(conn: &Connection, album_id: i64, paths: &[String]) -> Result<()> {
    {
        let mut stmt = conn.prepare("INSERT OR IGNORE INTO album_photos (album_id, photo_path) VALUES (?, ?)")?;
        for path in paths {
            stmt.execute(params![album_id, path])?;
        }
    }
    let existing_cover: Option<String> = conn
        .query_row("SELECT cover_photo_path FROM albums WHERE id = ?", [album_id], |r| r.get(0))
        .unwrap_or(None);
    if existing_cover.as_deref().map(|s| s.is_empty()).unwrap_or(true) {
        if let Some(first) = paths.first() {
            let _ = conn.execute(
                "UPDATE albums SET cover_photo_path = ? WHERE id = ?",
                params![first, album_id],
            );
        }
    }
    Ok(())
}

pub fn remove_photos_from_album(conn: &Connection, album_id: i64, paths: &[String]) -> Result<()> {
    {
        let mut stmt = conn.prepare("DELETE FROM album_photos WHERE album_id = ? AND photo_path = ?")?;
        for path in paths {
            stmt.execute(params![album_id, path])?;
        }
    }
    let existing_cover: Option<String> = conn
        .query_row("SELECT cover_photo_path FROM albums WHERE id = ?", [album_id], |r| r.get(0))
        .unwrap_or(None);
    if let Some(ref cov) = existing_cover {
        if paths.contains(cov) {
            let new_cover: Option<String> = conn
                .query_row(
                    "SELECT photo_path FROM album_photos WHERE album_id = ? LIMIT 1",
                    [album_id],
                    |r| r.get(0),
                )
                .ok();
            let _ = conn.execute(
                "UPDATE albums SET cover_photo_path = ? WHERE id = ?",
                params![new_cover, album_id],
            );
        }
    }
    Ok(())
}

pub fn delete_album(conn: &Connection, album_id: i64) -> Result<()> {
    conn.execute("DELETE FROM albums WHERE id = ?", params![album_id])?;
    conn.execute("DELETE FROM album_photos WHERE album_id = ?", params![album_id])?;
    Ok(())
}

pub fn rename_album(conn: &Connection, album_id: i64, new_name: &str) -> Result<()> {
    conn.execute(
        "UPDATE albums SET name = ? WHERE id = ?",
        params![new_name.trim(), album_id],
    )?;
    Ok(())
}

pub fn set_album_cover(conn: &Connection, album_id: i64, photo_path: &str) -> Result<()> {
    conn.execute(
        "UPDATE albums SET cover_photo_path = ? WHERE id = ?",
        params![photo_path, album_id],
    )?;
    Ok(())
}

pub fn get_people(conn: &Connection) -> Result<Vec<Person>> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, p.cover_face_id,
                SUM(CASE WHEN ph.trashed_at IS NULL AND f.id IS NOT NULL THEN 1 ELSE 0 END) as face_count
         FROM people p
         LEFT JOIN faces f ON f.person_id = p.id
         LEFT JOIN photos ph ON f.photo_path = ph.path
         GROUP BY p.id
         HAVING face_count > 0
         ORDER BY face_count DESC",
    )?;

    let rows = stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let raw_name: Option<String> = row.get(1)?;
        let name = raw_name.unwrap_or_else(|| format!("Person {}", id));
        Ok(Person {
            id,
            name,
            cover_face_id: row.get(2)?,
            face_count: row.get(3)?,
        })
    })?;

    let mut people = Vec::new();
    for person in rows {
        people.push(person?);
    }
    Ok(people)
}

pub fn completely_delete_photo_data(
    conn: &Connection,
    photo_path: &str,
    thumbnails_dir: &std::path::Path,
    faces_dir: &std::path::Path,
) -> Result<()> {
    let face_ids: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT id FROM faces WHERE photo_path = ?")?;
        let ids: Vec<i64> = stmt
            .query_map([photo_path], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        ids
    };
    for fid in face_ids {
        let face_crop = faces_dir.join(format!("{}.jpg", fid));
        if face_crop.exists() {
            let _ = std::fs::remove_file(&face_crop);
        }
    }
    let thumb = crate::media::thumbnail::get_thumbnail_path(photo_path, thumbnails_dir);
    if thumb.exists() {
        let _ = std::fs::remove_file(&thumb);
    }
    let _ = conn.execute("DELETE FROM photo_embeddings WHERE photo_path = ?", [photo_path]);
    let _ = conn.execute(
        "DELETE FROM face_embeddings WHERE face_id IN (SELECT id FROM faces WHERE photo_path = ?)",
        [photo_path],
    );
    let _ = conn.execute("DELETE FROM photos_fts WHERE path = ?", [photo_path]);
    conn.execute("DELETE FROM photos WHERE path = ?", [photo_path])?;
    Ok(())
}
