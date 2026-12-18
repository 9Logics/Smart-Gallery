use std::collections::HashMap;
use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use crate::app_state::AppState;
use crate::media::geocode;

pub async fn get_places(State(state): State<AppState>) -> impl IntoResponse {
    if let Some((body, ctype)) = state.get_cached_api("/api/places", 30) {
        return ([(header::CONTENT_TYPE, ctype)], body).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut stmt = match conn.prepare(
        "SELECT p.place_name, MIN(p.path), COUNT(p.path), c.place_name
         FROM photos p
         LEFT JOIN geocoding_cache c ON round(p.latitude, 3) = c.lat_rounded AND round(p.longitude, 3) = c.lon_rounded
         WHERE p.place_name IS NOT NULL
           AND p.trashed_at IS NULL
           AND NOT (p.latitude = 0 AND p.longitude = 0)
         GROUP BY p.place_name",
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let rows: Vec<(String, Option<String>, i64, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .collect();

    let mut cities: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
    let mut city_totals: HashMap<String, i64> = HashMap::new();

    for (place_name, sample_path, count, json_str) in rows {
        let mut city = "Unknown Location".to_string();
        if let Some(js) = json_str {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&js) {
                if let Some(addr) = val.get("address").and_then(|v| v.as_object()) {
                    for k in ["city", "county", "state_district", "state"] {
                        if let Some(cv) = addr.get(k).and_then(|v| v.as_str()) {
                            city = cv.to_string();
                            break;
                        }
                    }
                }
            }
        }
        *city_totals.entry(city.clone()).or_insert(0) += count;
        cities.entry(city).or_default().push(serde_json::json!({
            "name": place_name,
            "count": count,
            "sample_path": sample_path
        }));
    }

    let mut result: Vec<(i64, serde_json::Value)> = cities
        .into_iter()
        .map(|(city, mut places)| {
            places.sort_by(|a, b| {
                let ca = a.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
                let cb = b.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
                cb.cmp(&ca)
            });
            let tot = *city_totals.get(&city).unwrap_or(&0);
            (
                tot,
                serde_json::json!({
                    "city": city,
                    "places": places,
                    "total_count": tot
                }),
            )
        })
        .collect();

    result.sort_by(|a, b| b.0.cmp(&a.0));
    let final_vec: Vec<serde_json::Value> = result.into_iter().map(|(_, v)| v).collect();

    if let Ok(bytes) = serde_json::to_vec(&final_vec) {
        state.store_cached_api("/api/places".to_string(), bytes.clone(), "application/json".to_string());
        return ([(header::CONTENT_TYPE, "application/json")], bytes).into_response();
    }

    Json(final_vec).into_response()
}

pub async fn get_places_map_data(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut stmt = match conn.prepare(
        "SELECT path, latitude, longitude, place_name
         FROM photos
         WHERE latitude IS NOT NULL
           AND longitude IS NOT NULL
           AND trashed_at IS NULL
           AND NOT (latitude = 0 AND longitude = 0)",
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let data: Vec<serde_json::Value> = stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "path": r.get::<_, String>(0)?,
                "latitude": r.get::<_, f64>(1)?,
                "longitude": r.get::<_, f64>(2)?,
                "place_name": r.get::<_, Option<String>>(3)?
            }))
        })
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .collect();

    Json(data).into_response()
}

#[derive(Deserialize)]
pub struct ReworkPayload {
    pub threshold: Option<i64>,
}

pub async fn rework_places_grouping(
    State(state): State<AppState>,
    payload: Option<Json<ReworkPayload>>,
) -> impl IntoResponse {
    let threshold = payload.and_then(|p| p.0.threshold).unwrap_or(3);
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match geocode::update_smart_location_tags(&conn) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true, "threshold": threshold })).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}
