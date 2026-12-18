use std::collections::HashMap;
use std::path::Path;
use axum::{
    extract::{Path as AxumPath, State},
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use crate::ai::{self, cluster::cosine_distance};
use crate::app_state::AppState;
use crate::db::queries;
use crate::media::{is_video_path, thumbnail};

pub async fn list_people(State(state): State<AppState>) -> impl IntoResponse {
    if let Some((body, ctype)) = state.get_cached_api("/api/people", 30) {
        return ([(header::CONTENT_TYPE, ctype)], body).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    match queries::get_people(&conn) {
        Ok(people) => {
            if let Ok(bytes) = serde_json::to_vec(&people) {
                state.store_cached_api(
                    "/api/people".to_string(),
                    bytes.clone(),
                    "application/json".to_string(),
                );
                return ([(header::CONTENT_TYPE, "application/json")], bytes).into_response();
            }
            Json(people).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
pub struct RenamePersonPayload {
    pub id: Option<i64>,
    pub person_id: Option<i64>,
    pub name: Option<String>,
}

pub async fn rename_person(
    State(state): State<AppState>,
    Json(payload): Json<RenamePersonPayload>,
) -> impl IntoResponse {
    let Some(p_id) = payload.id.or(payload.person_id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid or missing ID format" }))).into_response();
    };
    let new_name = payload.name.unwrap_or_default().trim().to_string();
    if new_name.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing name" }))).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM people WHERE name = ? AND id != ?",
            params![new_name, p_id],
            |r| r.get(0),
        )
        .ok();

    let (message, merged_id) = if let Some(target_p_id) = existing_id {
        let _ = conn.execute(
            "UPDATE faces SET person_id = ? WHERE person_id = ?",
            params![target_p_id, p_id],
        );
        let _ = conn.execute("DELETE FROM people WHERE id = ?", [p_id]);
        ("Merged into existing person", Some(target_p_id))
    } else {
        let _ = conn.execute(
            "UPDATE people SET name = ? WHERE id = ?",
            params![new_name, p_id],
        );
        ("Renamed successfully", None)
    };

    state.clear_api_cache();
    let st_clone = state.clone();
    std::thread::spawn(move || {
        if let Ok(c) = st_clone.db_pool.get() {
            ai::run_incremental_clustering(&c);
        }
    });

    Json(serde_json::json!({
        "success": true,
        "message": message,
        "merged_id": merged_id
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct PersonIdPayload {
    pub id: Option<i64>,
    pub person_id: Option<i64>,
}

pub async fn unname_person(
    State(state): State<AppState>,
    Json(payload): Json<PersonIdPayload>,
) -> impl IntoResponse {
    let Some(p_id) = payload.id.or(payload.person_id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid or missing ID format" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let default_name = format!("Person {}", p_id);
    if let Err(e) = conn.execute("UPDATE people SET name = ? WHERE id = ?", params![default_name, p_id]) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }

    state.clear_api_cache();
    let st_clone = state.clone();
    std::thread::spawn(move || {
        if let Ok(c) = st_clone.db_pool.get() {
            ai::run_incremental_clustering(&c);
        }
    });

    Json(serde_json::json!({ "success": true })).into_response()
}

pub async fn delete_person(
    State(state): State<AppState>,
    Json(payload): Json<PersonIdPayload>,
) -> impl IntoResponse {
    let Some(p_id) = payload.id.or(payload.person_id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid or missing ID format" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let _ = conn.execute("UPDATE faces SET person_id = NULL WHERE person_id = ?", [p_id]);
    if let Err(e) = conn.execute("DELETE FROM people WHERE id = ?", [p_id]) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }

    state.clear_api_cache();
    let st_clone = state.clone();
    std::thread::spawn(move || {
        if let Ok(c) = st_clone.db_pool.get() {
            ai::run_incremental_clustering(&c);
        }
    });

    Json(serde_json::json!({ "success": true })).into_response()
}

#[derive(Deserialize)]
pub struct SetCoverPayload {
    pub person_id: Option<i64>,
    pub face_id: Option<i64>,
}

pub async fn set_person_cover(
    State(state): State<AppState>,
    Json(payload): Json<SetCoverPayload>,
) -> impl IntoResponse {
    let (Some(person_id), Some(face_id)) = (payload.person_id, payload.face_id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid or missing person_id or face_id format" }))).into_response();
    };

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let db_pid: Option<i64> = conn
        .query_row("SELECT person_id FROM faces WHERE id = ?", [face_id], |r| r.get(0))
        .ok()
        .flatten();
    if db_pid != Some(person_id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Face does not belong to specified person" })),
        )
            .into_response();
    }

    match conn.execute("UPDATE people SET cover_face_id = ? WHERE id = ?", params![face_id, person_id]) {
        Ok(_) => {
            state.clear_api_cache();
            Json(serde_json::json!({ "success": true })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn get_person_faces(
    State(state): State<AppState>,
    AxumPath(person_id): AxumPath<i64>,
) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut stmt = match conn.prepare(
        "SELECT f.id, f.photo_path FROM faces f
         JOIN photos ph ON f.photo_path = ph.path
         WHERE f.person_id = ? AND ph.trashed_at IS NULL",
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let faces: Vec<serde_json::Value> = stmt
        .query_map([person_id], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "photo_path": r.get::<_, String>(1)?
            }))
        })
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .collect();

    Json(serde_json::json!({ "faces": faces })).into_response()
}

#[derive(Deserialize)]
pub struct MergePeoplePayload {
    pub unknown_face_id: Option<i64>,
    pub person_id: Option<i64>,
}

pub async fn merge_people(
    State(state): State<AppState>,
    Json(payload): Json<MergePeoplePayload>,
) -> impl IntoResponse {
    let (Some(unknown_face_id), Some(person_id)) = (payload.unknown_face_id, payload.person_id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing parameters" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let _ = conn.execute(
        "UPDATE faces SET person_id = ?, is_manual = 1 WHERE id = ?",
        params![person_id, unknown_face_id],
    );
    state.clear_api_cache();
    let st_clone = state.clone();
    std::thread::spawn(move || {
        if let Ok(c) = st_clone.db_pool.get() {
            ai::run_incremental_clustering(&c);
        }
    });
    Json(serde_json::json!({ "success": true })).into_response()
}

#[derive(Deserialize)]
pub struct EditFaceTagPayload {
    pub face_id: Option<i64>,
    pub new_name: Option<String>,
}

pub async fn edit_face_tag(
    State(state): State<AppState>,
    Json(payload): Json<EditFaceTagPayload>,
) -> impl IntoResponse {
    let Some(face_id) = payload.face_id else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid or missing face_id format" }))).into_response();
    };
    let new_name = payload.new_name.unwrap_or_default().trim().to_string();

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let Ok((_, old_person_id)) = conn.query_row(
        "SELECT photo_path, person_id FROM faces WHERE id = ?",
        [face_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
    ) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Face not found" }))).into_response();
    };

    let new_person_id = if new_name.is_empty() {
        let _ = conn.execute("INSERT INTO people (name) VALUES (NULL)", []);
        let pid = conn.last_insert_rowid();
        let _ = conn.execute(
            "UPDATE people SET name = ? WHERE id = ?",
            params![format!("Person {}", pid), pid],
        );
        let _ = conn.execute("UPDATE faces SET person_id = ? WHERE id = ?", params![pid, face_id]);
        pid
    } else if let Ok(existing_id) = conn.query_row(
        "SELECT id FROM people WHERE LOWER(name) = LOWER(?)",
        [&new_name],
        |r| r.get::<_, i64>(0),
    ) {
        let _ = conn.execute(
            "UPDATE faces SET person_id = ? WHERE id = ?",
            params![existing_id, face_id],
        );
        existing_id
    } else {
        let _ = conn.execute("INSERT INTO people (name) VALUES (?)", [&new_name]);
        let pid = conn.last_insert_rowid();
        let _ = conn.execute("UPDATE faces SET person_id = ? WHERE id = ?", params![pid, face_id]);
        pid
    };

    if let Ok(cov_opt) = conn.query_row(
        "SELECT cover_face_id FROM people WHERE id = ?",
        [new_person_id],
        |r| r.get::<_, Option<i64>>(0),
    ) {
        if cov_opt.is_none() {
            if let Ok(first_fid) = conn.query_row(
                "SELECT id FROM faces WHERE person_id = ? LIMIT 1",
                [new_person_id],
                |r| r.get::<_, i64>(0),
            ) {
                let _ = conn.execute(
                    "UPDATE people SET cover_face_id = ? WHERE id = ?",
                    params![first_fid, new_person_id],
                );
            }
        }
    }

    if let Some(old_pid) = old_person_id {
        let rem: i64 = conn
            .query_row("SELECT COUNT(*) FROM faces WHERE person_id = ?", [old_pid], |r| r.get(0))
            .unwrap_or(1);
        if rem == 0 {
            if let Ok(old_name) = conn.query_row(
                "SELECT name FROM people WHERE id = ?",
                [old_pid],
                |r| r.get::<_, Option<String>>(0),
            ) {
                let is_unnamed = old_name.map(|n| n.starts_with("Person ")).unwrap_or(true);
                if is_unnamed {
                    let _ = conn.execute("DELETE FROM people WHERE id = ?", [old_pid]);
                }
            }
        }
    }

    state.clear_api_cache();
    let st_clone = state.clone();
    std::thread::spawn(move || {
        if let Ok(c) = st_clone.db_pool.get() {
            ai::run_incremental_clustering(&c);
        }
    });

    Json(serde_json::json!({ "success": true, "person_id": new_person_id })).into_response()
}

#[derive(Deserialize)]
pub struct AddToVideoPayload {
    pub video_path: Option<String>,
    pub person_id: Option<i64>,
}

pub async fn add_person_to_video(
    State(state): State<AppState>,
    Json(payload): Json<AddToVideoPayload>,
) -> impl IntoResponse {
    let (Some(path), Some(p_id)) = (payload.video_path, payload.person_id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing required fields (video_path, person_id)" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    if conn.query_row("SELECT id FROM people WHERE id = ?", [p_id], |r| r.get::<_, i64>(0)).is_err() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Person not found" }))).into_response();
    }
    if conn
        .query_row(
            "SELECT id FROM faces WHERE photo_path = ? AND person_id = ?",
            params![path, p_id],
            |r| r.get::<_, i64>(0),
        )
        .is_ok()
    {
        return Json(serde_json::json!({ "success": true, "already_exists": true })).into_response();
    }

    if let Err(e) = conn.execute(
        "INSERT INTO faces (photo_path, x, y, w, h, person_id, is_manual) VALUES (?, 0, 0, 0, 0, ?, 1)",
        params![path, p_id],
    ) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }

    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

#[derive(Deserialize)]
pub struct AddManualFacePayload {
    pub photo_path: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub person_id: Option<i64>,
    pub person_name: Option<String>,
}

pub async fn add_manual_face(
    State(state): State<AppState>,
    Json(payload): Json<AddManualFacePayload>,
) -> impl IntoResponse {
    let (Some(path), Some(x), Some(y), Some(w), Some(h)) =
        (payload.photo_path, payload.x, payload.y, payload.w, payload.h)
    else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing required fields" }))).into_response();
    };

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };

    let mut p_id = payload.person_id;
    let person_name = payload.person_name.unwrap_or_default().trim().to_string();
    if p_id.is_none() && !person_name.is_empty() {
        if let Ok(existing) = conn.query_row("SELECT id FROM people WHERE name = ?", [&person_name], |r| r.get::<_, i64>(0)) {
            p_id = Some(existing);
        } else {
            let _ = conn.execute("INSERT INTO people (name) VALUES (?)", [&person_name]);
            p_id = Some(conn.last_insert_rowid());
        }
    }

    let _ = conn.execute(
        "INSERT INTO faces (photo_path, x, y, w, h, person_id, is_manual) VALUES (?, ?, ?, ?, ?, ?, 1)",
        params![path, x as i64, y as i64, w as i64, h as i64, p_id],
    );
    let face_id = conn.last_insert_rowid();

    if let Some(pid) = p_id {
        if let Ok(cov) = conn.query_row("SELECT cover_face_id FROM people WHERE id = ?", [pid], |r| {
            r.get::<_, Option<i64>>(0)
        }) {
            if cov.is_none() {
                let _ = conn.execute(
                    "UPDATE people SET cover_face_id = ? WHERE id = ?",
                    params![face_id, pid],
                );
            }
        }
    }

    state.clear_api_cache();
    Json(serde_json::json!({ "success": true, "face_id": face_id, "person_id": p_id })).into_response()
}

#[derive(Deserialize)]
pub struct DeleteFacePayload {
    pub face_id: Option<i64>,
}

pub async fn delete_face(
    State(state): State<AppState>,
    Json(payload): Json<DeleteFacePayload>,
) -> impl IntoResponse {
    let Some(face_id) = payload.face_id else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing face ID" }))).into_response();
    };
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    if let Ok(Some(p_id)) = conn.query_row("SELECT person_id FROM faces WHERE id = ?", [face_id], |r| {
        r.get::<_, Option<i64>>(0)
    }) {
        if let Ok(Some(cov_id)) =
            conn.query_row("SELECT cover_face_id FROM people WHERE id = ?", [p_id], |r| {
                r.get::<_, Option<i64>>(0)
            })
        {
            if cov_id == face_id {
                let new_cover: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM faces WHERE person_id = ? AND id != ? LIMIT 1",
                        params![p_id, face_id],
                        |r| r.get(0),
                    )
                    .ok();
                let _ = conn.execute(
                    "UPDATE people SET cover_face_id = ? WHERE id = ?",
                    params![new_cover, p_id],
                );
            }
        }
    }

    let _ = conn.execute(
        "UPDATE faces SET person_id = NULL, is_manual = -1 WHERE id = ?",
        [face_id],
    );
    state.clear_api_cache();
    Json(serde_json::json!({ "success": true })).into_response()
}

pub async fn rescan_faces(State(state): State<AppState>) -> impl IntoResponse {
    if state.is_scanning() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "A scan is already in progress" })),
        )
            .into_response();
    }

    state.queue_scan("face_rescan", |st| {
        st.begin_scan("Rescanning Faces (Recall Optimized)", 0);
        let Ok(conn) = st.db_pool.get() else {
            st.set_scan_idle("");
            return;
        };
        let photos: Vec<String> = conn
            .prepare("SELECT path FROM photos WHERE trashed_at IS NULL")
            .ok()
            .map(|mut s| {
                s.query_map([], |r| r.get::<_, String>(0))
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .collect()
            })
            .unwrap_or_default();

        let _ = conn.execute("DELETE FROM faces WHERE is_manual = 0 OR is_manual IS NULL", []);
        let _ = conn.execute(
            "DELETE FROM people
             WHERE id NOT IN (SELECT DISTINCT person_id FROM faces WHERE person_id IS NOT NULL)
               AND (name IS NULL OR name LIKE 'Person %')",
            [],
        );

        st.update_scan_progress(None, Some(0), Some(photos.len()), Some("Initializing face rescan..."));
        for (idx, p) in photos.iter().enumerate() {
            if st.is_cancel_requested() {
                break;
            }
            let pb = Path::new(p);
            if pb.exists() {
                let _ = ai::detect_faces_on_photo_dedup(&conn, &st, pb, 0.5);
            }
            let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
            st.update_scan_progress(None, Some(idx + 1), None, Some(fname));
        }

        ai::run_incremental_clustering(&conn);
        st.set_scan_idle("");
    });

    Json(serde_json::json!({ "success": true })).into_response()
}

pub async fn force_cluster(State(state): State<AppState>) -> impl IntoResponse {
    state.queue_scan("force_cluster", |st| {
        st.begin_scan("Clustering Faces", 1);
        if let Ok(conn) = st.db_pool.get() {
            ai::run_incremental_clustering(&conn);
        }
        st.update_scan_progress(None, Some(1), Some(1), None);
        st.set_scan_idle("");
    });
    Json(serde_json::json!({ "success": true, "message": "Clustering started" }))
}

pub async fn safe_rescan_faces(State(state): State<AppState>) -> impl IntoResponse {
    state.queue_scan("safe_face_rescan", |st| {
        st.begin_scan("Safe Face Rescan (Preserving Names)", 0);
        let Ok(conn) = st.db_pool.get() else {
            st.set_scan_idle("");
            return;
        };

        let mut paths_no_faces: Vec<String> = conn
            .prepare(
                "SELECT path FROM photos
                 WHERE trashed_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM faces WHERE faces.photo_path = photos.path)",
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
            .unwrap_or_default();

        paths_no_faces.sort_by_key(|p| if is_video_path(Path::new(p)) { 1u8 } else { 0u8 });
        st.update_scan_progress(None, Some(0), Some(paths_no_faces.len()), None);

        for (i, p) in paths_no_faces.iter().enumerate() {
            if st.is_cancel_requested() {
                break;
            }
            let pb = Path::new(p);
            if pb.exists() {
                let _ = ai::detect_faces_on_photo_dedup(&conn, &st, pb, 0.8);
            }
            let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
            st.update_scan_progress(None, Some(i + 1), None, Some(fname));
        }

        ai::run_incremental_clustering(&conn);
        st.set_scan_idle("");
    });

    Json(serde_json::json!({ "success": true, "message": "Safe face rescan started" }))
}

pub fn blob_to_f32_vec(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub fn f32_vec_to_blob(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub async fn get_training_pairs(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let named_faces: Vec<(i64, Vec<u8>, String, String, i64)> = conn
        .prepare(
            "SELECT f.id, fe.embedding, f.photo_path, p.name, p.id
             FROM faces f
             JOIN people p ON f.person_id = p.id
             JOIN face_embeddings fe ON f.id = fe.face_id
             WHERE p.name != 'Unknown' AND fe.embedding IS NOT NULL
             LIMIT 50",
        )
        .ok()
        .map(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default();

    let unassigned_faces: Vec<(i64, Vec<u8>, String)> = conn
        .prepare(
            "SELECT f.id, fe.embedding, f.photo_path
             FROM faces f
             JOIN face_embeddings fe ON f.id = fe.face_id
             WHERE fe.embedding IS NOT NULL
               AND (f.person_id IS NULL OR f.person_id IN (SELECT id FROM people WHERE name = 'Unknown'))
             LIMIT 200",
        )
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

    let mut pairs: Vec<(f32, serde_json::Value)> = Vec::new();
    for (nf_id, nf_blob, nf_photo, pname, pid) in named_faces.into_iter().take(10) {
        let n_emb = blob_to_f32_vec(&nf_blob);
        for (uf_id, uf_blob, uf_photo) in &unassigned_faces {
            let u_emb = blob_to_f32_vec(uf_blob);
            if u_emb.len() != n_emb.len() || u_emb.is_empty() {
                continue;
            }
            let dist = cosine_distance(&n_emb, &u_emb);
            if dist > 0.4 && dist < 0.75 {
                pairs.push((
                    dist,
                    serde_json::json!({
                        "distance": dist,
                        "person_id": pid,
                        "person_name": pname,
                        "named_face_id": nf_id,
                        "unknown_face_id": uf_id,
                        "named_photo": nf_photo,
                        "unknown_photo": uf_photo
                    }),
                ));
                if pairs.len() >= 5 {
                    break;
                }
            }
        }
        if pairs.len() >= 5 {
            break;
        }
    }

    pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let sorted: Vec<serde_json::Value> = pairs.into_iter().map(|(_, v)| v).collect();
    Json(serde_json::json!({ "pairs": sorted })).into_response()
}

pub async fn reevaluate_faces(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let rows: Vec<(i64, Vec<u8>)> = conn
        .prepare(
            "SELECT p.id, fe.embedding
             FROM faces f
             JOIN people p ON f.person_id = p.id
             JOIN face_embeddings fe ON f.id = fe.face_id
             WHERE p.name NOT LIKE 'Person %' AND fe.embedding IS NOT NULL AND (f.is_manual != -1 OR f.is_manual IS NULL)",
        )
        .ok()
        .map(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default();

    let mut person_embs: HashMap<i64, Vec<Vec<f32>>> = HashMap::new();
    for (pid, blob) in rows {
        let v = blob_to_f32_vec(&blob);
        if !v.is_empty() {
            person_embs.entry(pid).or_default().push(v);
        }
    }

    let mut centroids: HashMap<i64, Vec<f32>> = HashMap::new();
    for (pid, embs) in person_embs {
        let dim = embs[0].len();
        let mut sum = vec![0.0f32; dim];
        let mut count = 0usize;
        for e in embs {
            if e.len() == dim {
                for (i, val) in e.iter().enumerate() {
                    sum[i] += val;
                }
                count += 1;
            }
        }
        if count > 0 {
            for v in &mut sum {
                *v /= count as f32;
            }
            centroids.insert(pid, sum);
        }
    }

    if centroids.is_empty() {
        return Json(serde_json::json!({ "success": true, "reassigned": 0, "unassigned": 0 })).into_response();
    }

    let face_rows: Vec<(i64, i64, Vec<u8>)> = conn
        .prepare(
            "SELECT f.id, f.person_id, fe.embedding
             FROM faces f
             JOIN people p ON f.person_id = p.id
             JOIN face_embeddings fe ON f.id = fe.face_id
             WHERE p.name NOT LIKE 'Person %' AND fe.embedding IS NOT NULL
               AND (f.is_manual = 0 OR f.is_manual IS NULL)",
        )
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

    let mut reassigned = 0usize;
    let mut unassigned = 0usize;

    for (f_id, current_pid, blob) in face_rows {
        let emb = blob_to_f32_vec(&blob);
        let mut best_other_pid = None;
        let mut best_other_dist = 1.0f32;
        let mut current_dist = 1.0f32;

        for (&pid, centroid) in &centroids {
            if emb.len() != centroid.len() {
                continue;
            }
            let dist = cosine_distance(&emb, centroid);
            if pid == current_pid {
                current_dist = dist;
            } else if dist < best_other_dist {
                best_other_dist = dist;
                best_other_pid = Some(pid);
            }
        }

        if let Some(other_id) = best_other_pid {
            if best_other_dist < 0.4 && best_other_dist < current_dist - 0.05 {
                let _ = conn.execute(
                    "UPDATE faces SET person_id = ? WHERE id = ?",
                    params![other_id, f_id],
                );
                reassigned += 1;
                continue;
            }
        }
        if current_dist > 0.48 {
            let _ = conn.execute("UPDATE faces SET person_id = NULL WHERE id = ?", [f_id]);
            unassigned += 1;
        }
    }

    let _ = thumbnail::md5_hex(b""); // keeps module reference clean if unused otherwise
    state.clear_api_cache();
    Json(serde_json::json!({
        "success": true,
        "reassigned": reassigned,
        "unassigned": unassigned
    }))
    .into_response()
}
