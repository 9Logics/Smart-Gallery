use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use crate::app_state::AppState;
use crate::db::queries;

pub async fn list_albums(State(state): State<AppState>) -> impl IntoResponse {
    if let Some((body, ctype)) = state.get_cached_api("/api/albums", 30) {
        return ([(header::CONTENT_TYPE, ctype)], body).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::get_albums(&conn) {
        Ok(albums) => {
            if let Ok(bytes) = serde_json::to_vec(&albums) {
                state.store_cached_api("/api/albums".to_string(), bytes.clone(), "application/json".to_string());
                return ([(header::CONTENT_TYPE, "application/json")], bytes).into_response();
            }
            Json(albums).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
pub struct CreateAlbumPayload {
    pub name: String,
}

pub async fn create_album(
    State(state): State<AppState>,
    Json(payload): Json<CreateAlbumPayload>,
) -> impl IntoResponse {
    let name = payload.name.trim().to_string();
    if name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Album name cannot be empty" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::create_album(&conn, &name) {
        Ok(id) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true, "album_id": id })).into_response()
        }
        Err(_) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "An album with this name already exists" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct AlbumPhotosPayload {
    pub album_id: Option<i64>,
    #[serde(default)]
    pub photos: Vec<String>,
}

pub async fn add_photos(
    State(state): State<AppState>,
    Json(payload): Json<AlbumPhotosPayload>,
) -> impl IntoResponse {
    let Some(album_id) = payload.album_id else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or photos" })),
        )
            .into_response();
    };
    if payload.photos.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or photos" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::add_photos_to_album(&conn, album_id, &payload.photos) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

pub async fn remove_photos(
    State(state): State<AppState>,
    Json(payload): Json<AlbumPhotosPayload>,
) -> impl IntoResponse {
    let Some(album_id) = payload.album_id else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or photos" })),
        )
            .into_response();
    };
    if payload.photos.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or photos" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::remove_photos_from_album(&conn, album_id, &payload.photos) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
pub struct DeleteAlbumPayload {
    pub album_id: Option<i64>,
}

pub async fn delete_album(
    State(state): State<AppState>,
    Json(payload): Json<DeleteAlbumPayload>,
) -> impl IntoResponse {
    let Some(album_id) = payload.album_id else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id" })),
        )
            .into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::delete_album(&conn, album_id) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
pub struct RenameAlbumPayload {
    pub album_id: Option<i64>,
    pub new_name: Option<String>,
}

pub async fn rename_album(
    State(state): State<AppState>,
    Json(payload): Json<RenameAlbumPayload>,
) -> impl IntoResponse {
    let (Some(album_id), Some(new_name)) = (payload.album_id, payload.new_name) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or new_name" })),
        )
            .into_response();
    };
    if new_name.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or new_name" })),
        )
            .into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::rename_album(&conn, album_id, &new_name) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true })).into_response()
        }
        Err(_) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "An album with that name already exists" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct SetAlbumCoverPayload {
    pub album_id: Option<i64>,
    pub photo_path: Option<String>,
}

pub async fn set_album_cover(
    State(state): State<AppState>,
    Json(payload): Json<SetAlbumCoverPayload>,
) -> impl IntoResponse {
    let (Some(album_id), Some(photo_path)) = (payload.album_id, payload.photo_path) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing album_id or photo_path" })),
        )
            .into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::set_album_cover(&conn, album_id, &photo_path) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}
