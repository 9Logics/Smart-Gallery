use std::time::{Duration, Instant};
use rusqlite::{params, Connection};
use crate::app_state::AppState;

pub fn extract_smart_location(data: &serde_json::Value) -> Option<String> {
    let valid_keys = [
        "amenity",
        "building",
        "shop",
        "office",
        "historic",
        "tourism",
        "leisure",
        "aeroway",
        "neighbourhood",
        "suburb",
        "village",
        "hamlet",
        "town",
        "city_district",
        "borough",
        "city",
        "county",
        "state_district",
        "state",
        "country",
    ];

    if let Some(addr) = data.get("address").and_then(|v| v.as_object()) {
        for k in valid_keys {
            if let Some(val) = addr.get(k).and_then(|v| v.as_str()) {
                if !val.trim().is_empty() {
                    return Some(val.to_string());
                }
            }
        }
        if let Some(road) = addr.get("road").and_then(|v| v.as_str()) {
            if !road.to_lowercase().contains("highway") && !road.trim().is_empty() {
                return Some(road.to_string());
            }
        }
    }

    data.get("display_name")
        .and_then(|v| v.as_str())
        .and_then(|dn| dn.split(',').next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub fn reverse_geocode(conn: &Connection, state: &AppState, lat: f64, lon: f64) -> Option<String> {
    let lat_r = round3(lat);
    let lon_r = round3(lon);

    if let Ok(cached) = conn.query_row(
        "SELECT place_name FROM geocoding_cache WHERE lat_rounded = ? AND lon_rounded = ?",
        params![lat_r, lon_r],
        |r| r.get::<_, String>(0),
    ) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&cached) {
            return extract_smart_location(&val).or(Some(cached));
        }
        return Some(cached);
    }

    // Strict 1 req/sec Nominatim rate limit across worker threads
    {
        let mut guard = state.geocode_lock.lock().unwrap();
        if let Some(last) = *guard {
            let elapsed = last.elapsed();
            if elapsed < Duration::from_secs(1) {
                std::thread::sleep(Duration::from_secs(1) - elapsed);
            }
        }
        *guard = Some(Instant::now());
    }

    let url = format!(
        "https://nominatim.openstreetmap.org/reverse?format=json&lat={}&lon={}&zoom=18&addressdetails=1",
        lat, lon
    );

    let resp = ureq::get(&url)
        .set("User-Agent", "LocalSmartGalleryApp/1.0 (contact@anurag.dev)")
        .timeout(Duration::from_secs(5))
        .call();

    match resp {
        Ok(r) => {
            if let Ok(data) = r.into_json::<serde_json::Value>() {
                if let Ok(json_str) = serde_json::to_string(&data) {
                    let _ = conn.execute(
                        "INSERT OR REPLACE INTO geocoding_cache (lat_rounded, lon_rounded, place_name) VALUES (?, ?, ?)",
                        params![lat_r, lon_r, json_str],
                    );
                }
                return extract_smart_location(&data);
            }
        }
        Err(e) => {
            tracing::warn!("Online reverse geocoding failed for ({}, {}): {}", lat, lon, e);
        }
    }

    None
}

pub fn update_smart_location_tags(conn: &Connection) -> anyhow::Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT p.path, c.place_name
         FROM photos p
         JOIN geocoding_cache c
           ON round(p.latitude, 3) = c.lat_rounded AND round(p.longitude, 3) = c.lon_rounded
         WHERE p.latitude IS NOT NULL AND c.place_name LIKE '{%'",
    )?;
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(Result::ok)
        .collect();

    let mut updated = 0;
    let mut upd = conn.prepare("UPDATE photos SET place_name = ? WHERE path = ?")?;
    for (path, json_str) in rows {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(tag) = extract_smart_location(&val) {
                if upd.execute(params![tag, path]).is_ok() {
                    updated += 1;
                }
            }
        }
    }
    Ok(updated)
}
