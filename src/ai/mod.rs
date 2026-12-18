pub mod aesthetics;
pub mod clip;
pub mod clip_tokenizer;
pub mod cluster;
pub mod face;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use anyhow::Result;
use image::DynamicImage;
use ort::environment::Environment;
use rusqlite::{params, Connection};

use crate::ai::clip::{ClipTextEngine, ClipVisionEngine};
use crate::ai::cluster::{cosine_distance, dbscan_clustering};
use crate::ai::face::FaceEngine;
use crate::api::people::{blob_to_f32_vec, f32_vec_to_blob};
use crate::app_state::AppState;
use crate::media::{is_video_path, thumbnail, video};

static ORT_ENV: OnceLock<Arc<Environment>> = OnceLock::new();
static ORT_INIT_LOCK: Mutex<()> = Mutex::new(());

pub fn get_ort_env() -> Result<Arc<Environment>> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(Arc::clone(env));
    }
    let _guard = ORT_INIT_LOCK.lock().unwrap();
    if let Some(env) = ORT_ENV.get() {
        return Ok(Arc::clone(env));
    }
    let env = Arc::new(
        ort::init()
            .with_name("project-gallery-one")
            .build()
            .map_err(|e| anyhow::anyhow!("Failed to initialize ONNX Runtime: {}", e))?,
    );
    let _ = ORT_ENV.set(Arc::clone(&env));
    Ok(env)
}

fn with_face_engine<R>(
    state: &AppState,
    f: impl FnOnce(&mut FaceEngine) -> Result<R>,
) -> Result<R> {
    let mut guard = state.face_engine.lock().unwrap();
    if guard.is_none() {
        let loaded = FaceEngine::load(&state.config)?;
        tracing::info!("Loaded YuNet + SFace ONNX models");
        *guard = Some(loaded);
    }
    let engine = guard.as_mut().unwrap();
    f(engine)
}

fn with_clip_text<R>(
    state: &AppState,
    f: impl FnOnce(&mut ClipTextEngine) -> Result<R>,
) -> Result<R> {
    let mut guard = state.clip_text.lock().unwrap();
    if guard.is_none() {
        let loaded = ClipTextEngine::load(&state.config)?;
        tracing::info!("Loaded CLIP text ONNX model + tokenizer");
        *guard = Some(loaded);
    }
    let engine = guard.as_mut().unwrap();
    f(engine)
}

fn with_clip_vision<R>(
    state: &AppState,
    f: impl FnOnce(&mut ClipVisionEngine) -> Result<R>,
) -> Result<R> {
    let mut guard = state.clip_vision.lock().unwrap();
    if guard.is_none() {
        let loaded = ClipVisionEngine::load(&state.config)?;
        tracing::info!("Loaded CLIP vision ONNX model");
        *guard = Some(loaded);
    }
    let engine = guard.as_mut().unwrap();
    f(engine)
}

pub fn compute_iou(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> f64 {
    let ix_a = a.0.max(b.0);
    let iy_a = a.1.max(b.1);
    let ix_b = (a.0 + a.2).min(b.0 + b.2);
    let iy_b = (a.1 + a.3).min(b.1 + b.3);
    let inter = (ix_b - ix_a).max(0) as f64 * (iy_b - iy_a).max(0) as f64;
    let a_area = (a.2 * a.3).max(0) as f64;
    let b_area = (b.2 * b.3).max(0) as f64;
    let denom = a_area + b_area - inter;
    if denom > 0.0 {
        inter / denom
    } else {
        0.0
    }
}

pub fn compute_iom(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> f64 {
    let ix_a = a.0.max(b.0);
    let iy_a = a.1.max(b.1);
    let ix_b = (a.0 + a.2).min(b.0 + b.2);
    let iy_b = (a.1 + a.3).min(b.1 + b.3);
    let inter = (ix_b - ix_a).max(0) as f64 * (iy_b - iy_a).max(0) as f64;
    let min_area = (a.2 * a.3).min(b.2 * b.3).max(0) as f64;
    if min_area > 0.0 {
        inter / min_area
    } else {
        0.0
    }
}

fn load_image_for_face_ai(photo_path: &Path, state: &AppState) -> Option<DynamicImage> {
    let path_str = photo_path.to_string_lossy();
    if is_video_path(photo_path) {
        // Video face coordinates correspond to the extracted 360x360 thumbnail
        let thumb_path = thumbnail::get_thumbnail_path(&path_str, &state.config.thumbnails_dir);
        if !thumb_path.exists() {
            let _ = video::extract_video_frame(photo_path, &thumb_path, &state.config.ffmpeg_bin);
        }
        if thumb_path.exists() {
            if let Ok(img) = image::open(&thumb_path) {
                return Some(img);
            }
        }
        return video::decode_video_frame_image(photo_path, &state.config.ffmpeg_bin)
            .ok()
            .map(|im| im.resize(360, 360, image::imageops::FilterType::Triangle));
    }

    thumbnail::decode_image_with_orientation(photo_path, &state.config.ffmpeg_bin).ok()
}

fn load_thumbnail_or_image_for_clip(photo_path: &Path, state: &AppState) -> Option<DynamicImage> {
    let path_str = photo_path.to_string_lossy();
    let thumb_path = thumbnail::get_thumbnail_path(&path_str, &state.config.thumbnails_dir);
    if thumb_path.exists() {
        if let Ok(img) = image::open(&thumb_path) {
            return Some(img);
        }
    }
    if is_video_path(photo_path) {
        let _ = video::extract_video_frame(photo_path, &thumb_path, &state.config.ffmpeg_bin);
        if thumb_path.exists() {
            return image::open(&thumb_path).ok();
        }
        return video::decode_video_frame_image(photo_path, &state.config.ffmpeg_bin).ok();
    }
    thumbnail::decode_image_with_orientation(photo_path, &state.config.ffmpeg_bin).ok()
}

pub fn detect_faces_on_photo_dedup(
    conn: &Connection,
    state: &AppState,
    photo_path: &Path,
    min_confidence: f32,
) -> usize {
    if !photo_path.exists() {
        return 0;
    }

    let Some(img) = load_image_for_face_ai(photo_path, state) else {
        return 0;
    };

    let detections = match with_face_engine(state, |engine| {
        engine.detect_and_embed(&img, min_confidence)
    }) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("Face detection failed on {:?}: {}", photo_path, e);
            return 0;
        }
    };

    if detections.is_empty() {
        return 0;
    }

    let path_str = photo_path.to_string_lossy().to_string();
    // Include existing active, manual, AND ignored (is_manual = -1) boxes to avoid re-adding deleted detections
    let mut existing_boxes: Vec<(i64, i64, i64, i64)> = conn
        .prepare("SELECT x, y, w, h FROM faces WHERE photo_path = ?")
        .ok()
        .map(|mut s| {
            s.query_map([&path_str], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect()
        })
        .unwrap_or_default();

    let mut added = 0usize;
    for det in detections {
        let new_box = (det.x, det.y, det.w, det.h);
        if existing_boxes
            .iter()
            .any(|&eb| compute_iou(new_box, eb) > 0.35 || compute_iom(new_box, eb) > 0.6)
        {
            continue;
        }

        if conn
            .execute(
                "INSERT INTO faces (photo_path, x, y, w, h, person_id, is_manual)
                 VALUES (?, ?, ?, ?, ?, NULL, 0)",
                params![path_str, det.x, det.y, det.w, det.h],
            )
            .is_ok()
        {
            let face_id = conn.last_insert_rowid();
            let blob = f32_vec_to_blob(&det.embedding);
            let _ = conn.execute(
                "INSERT OR REPLACE INTO face_embeddings (face_id, embedding) VALUES (?, ?)",
                params![face_id, blob],
            );
            existing_boxes.push(new_box);
            added += 1;
        }
    }

    added
}

pub fn run_incremental_clustering(conn: &Connection) {
    // 1. Compute normalized centroids for existing people (both named and unnamed clusters)
    let mut person_sums: HashMap<i64, (Vec<f32>, usize)> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT f.person_id, fe.embedding
         FROM faces f
         JOIN face_embeddings fe ON f.id = fe.face_id
         JOIN photos p ON f.photo_path = p.path
         WHERE f.person_id IS NOT NULL
           AND (f.is_manual != -1 OR f.is_manual IS NULL)
           AND p.trashed_at IS NULL",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
        }) {
            for row in rows.filter_map(Result::ok) {
                let (pid, blob) = row;
                let emb = blob_to_f32_vec(&blob);
                if emb.is_empty() {
                    continue;
                }
                let entry = person_sums
                    .entry(pid)
                    .or_insert_with(|| (vec![0.0f32; emb.len()], 0));
                if entry.0.len() == emb.len() {
                    for (acc, &v) in entry.0.iter_mut().zip(emb.iter()) {
                        *acc += v;
                    }
                    entry.1 += 1;
                }
            }
        }
    }

    let centroids: Vec<(i64, Vec<f32>)> = person_sums
        .into_iter()
        .filter_map(|(pid, (mut sum, count))| {
            if count == 0 {
                return None;
            }
            let norm = sum.iter().map(|&v| v * v).sum::<f32>().sqrt();
            if norm > 1e-12 {
                for v in &mut sum {
                    *v /= norm;
                }
            }
            Some((pid, sum))
        })
        .collect();

    // 2. Gather unassigned faces on non-trashed photos
    let unassigned: Vec<(i64, Vec<f32>)> = conn
        .prepare(
            "SELECT f.id, fe.embedding
             FROM faces f
             JOIN face_embeddings fe ON f.id = fe.face_id
             JOIN photos p ON f.photo_path = p.path
             WHERE f.person_id IS NULL
               AND (f.is_manual = 0 OR f.is_manual IS NULL)
               AND p.trashed_at IS NULL
             ORDER BY f.id ASC",
        )
        .ok()
        .map(|mut stmt| {
            stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter_map(|(fid, blob)| {
                    let emb = blob_to_f32_vec(&blob);
                    if emb.is_empty() {
                        None
                    } else {
                        Some((fid, emb))
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    if unassigned.is_empty() {
        ensure_people_covers(conn);
        return;
    }

    // 3. Match against existing centroids (cosine distance < 0.40)
    let mut still_unassigned: Vec<(i64, Vec<f32>)> = Vec::new();
    for (face_id, emb) in unassigned {
        let mut best_pid = None;
        let mut best_dist = 0.40_f32;
        for (pid, centroid) in &centroids {
            let d = cosine_distance(&emb, centroid);
            if d < best_dist {
                best_dist = d;
                best_pid = Some(*pid);
            }
        }
        if let Some(pid) = best_pid {
            let _ = conn.execute(
                "UPDATE faces SET person_id = ? WHERE id = ?",
                params![pid, face_id],
            );
        } else {
            still_unassigned.push((face_id, emb));
        }
    }

    // 4. Cluster remaining unassigned faces via DBSCAN (eps = 0.45, min_samples = 2)
    if !still_unassigned.is_empty() {
        let embs: Vec<Vec<f32>> = still_unassigned.iter().map(|(_, e)| e.clone()).collect();
        let labels = dbscan_clustering(&embs, 0.45, 2);

        let mut clusters: HashMap<i32, Vec<i64>> = HashMap::new();
        for (idx, &label) in labels.iter().enumerate() {
            if label >= 0 {
                clusters
                    .entry(label)
                    .or_default()
                    .push(still_unassigned[idx].0);
            }
        }

        for (_label, face_ids) in clusters {
            if let Some(&cover_face) = face_ids.first() {
                if conn
                    .execute(
                        "INSERT INTO people (name, cover_face_id) VALUES (NULL, ?)",
                        [cover_face],
                    )
                    .is_ok()
                {
                    let new_pid = conn.last_insert_rowid();
                    if let Ok(mut stmt) =
                        conn.prepare("UPDATE faces SET person_id = ? WHERE id = ?")
                    {
                        for fid in face_ids {
                            let _ = stmt.execute(params![new_pid, fid]);
                        }
                    }
                }
            }
        }
    }

    ensure_people_covers(conn);
}

fn ensure_people_covers(conn: &Connection) {
    let people_missing_cover: Vec<i64> = conn
        .prepare(
            "SELECT id FROM people
             WHERE cover_face_id IS NULL
                OR cover_face_id NOT IN (
                    SELECT id FROM faces WHERE (is_manual != -1 OR is_manual IS NULL)
                )",
        )
        .ok()
        .map(|mut s| {
            s.query_map([], |r| r.get::<_, i64>(0))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default();

    for pid in people_missing_cover {
        let fallback_face: Option<i64> = conn
            .query_row(
                "SELECT f.id FROM faces f
                 JOIN photos p ON f.photo_path = p.path
                 WHERE f.person_id = ? AND (f.is_manual != -1 OR f.is_manual IS NULL) AND p.trashed_at IS NULL
                 LIMIT 1",
                [pid],
                |r| r.get(0),
            )
            .ok();
        if let Some(fid) = fallback_face {
            let _ = conn.execute(
                "UPDATE people SET cover_face_id = ? WHERE id = ?",
                params![fid, pid],
            );
        }
    }
}

fn try_get_cached_clip_emb(conn: &Connection, path: &str) -> Option<[f32; 512]> {
    let blob: Vec<u8> = conn
        .query_row(
            "SELECT clip_embedding FROM photo_embeddings WHERE photo_path = ?",
            [path],
            |r| r.get(0),
        )
        .ok()?;
    let vec = blob_to_f32_vec(&blob);
    if vec.len() != 512 {
        return None;
    }
    let mut arr = [0.0f32; 512];
    arr.copy_from_slice(&vec);
    Some(arr)
}

pub fn check_hero_scene(state: &AppState, path: &Path) -> Option<bool> {
    if !path.exists() {
        return None;
    }

    let img = load_thumbnail_or_image_for_clip(path, state)?;
    if !aesthetics::is_aesthetic_scenic(&img) {
        return Some(false);
    }

    // Fast path: reuse stored 512-d CLIP image embedding if already computed
    let path_str = path.to_string_lossy().to_string();
    if let Ok(conn) = state.db_pool.get() {
        if let Some(cached_emb) = try_get_cached_clip_emb(&conn, &path_str) {
            if let Ok(res) = with_clip_text(state, |clip| clip.is_scenic_hero(&cached_emb)) {
                return Some(res);
            }
        }
    }

    let img_emb = match with_clip_vision(state, |clip| {
        let embeds = clip.encode_images(&[img])?;
        Ok(embeds[0])
    }) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("CLIP hero vision encode failed for {:?}: {}", path, e);
            return Some(true);
        }
    };

    match with_clip_text(state, |clip| clip.is_scenic_hero(&img_emb)) {
        Ok(res) => Some(res),
        Err(e) => {
            tracing::warn!("CLIP hero text compare failed for {:?}: {}", path, e);
            Some(true)
        }
    }
}

pub fn run_hero_ai_scan(st: &AppState) {
    let Ok(conn) = st.db_pool.get() else {
        st.begin_scan("Hero AI Aesthetic Scan", 0);
        st.set_scan_idle("");
        return;
    };

    let candidates: Vec<String> = conn
        .prepare(
            "SELECT path FROM photos
             WHERE trashed_at IS NULL AND archived_at IS NULL
               AND UPPER(file_type) IN ('JPG', 'JPEG', 'PNG', 'HEIC', 'WEBP')
               AND width > height
               AND path NOT IN (SELECT photo_path FROM faces)
             ORDER BY date_taken DESC LIMIT 400",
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

    let ov = st.load_hero_overrides();
    let blacklist: HashSet<String> = ov.blacklist.into_iter().collect();

    let todo: Vec<String> = {
        let cache = st.hero_cache.read().unwrap();
        candidates
            .into_iter()
            .filter(|p| !blacklist.contains(p) && !cache.contains_key(p))
            .collect()
    };

    st.begin_scan("Hero AI Aesthetic Scan", todo.len());
    let mut dirty = false;

    for (i, p) in todo.iter().enumerate() {
        if st.is_cancel_requested() {
            break;
        }
        let pb = Path::new(p);
        let fname = pb.file_name().and_then(|n| n.to_str()).unwrap_or("");
        st.update_scan_progress(None, Some(i), None, Some(fname));

        if let Some(is_scenic) = check_hero_scene(st, pb) {
            st.hero_cache.write().unwrap().insert(p.clone(), is_scenic);
            dirty = true;
        }

        if dirty && (i + 1) % 20 == 0 {
            st.save_hero_cache();
            dirty = false;
        }
        st.update_scan_progress(None, Some(i + 1), None, Some(fname));
    }

    if dirty {
        st.save_hero_cache();
    }
    st.clear_api_cache();
    st.set_scan_idle("");
}

pub fn run_object_ai_scan(st: &AppState) {
    let Ok(conn) = st.db_pool.get() else {
        st.begin_scan("Object AI Scan", 0);
        st.set_scan_idle("");
        return;
    };

    let todo: Vec<String> = conn
        .prepare(
            "SELECT p.path FROM photos p
             LEFT JOIN photo_embeddings pe ON p.path = pe.photo_path
             WHERE p.trashed_at IS NULL
               AND (p.ai_tags IS NULL OR p.ai_tags = '' OR pe.clip_embedding IS NULL)
             ORDER BY p.date_taken DESC",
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

    st.begin_scan("Object AI Scan (CLIP Tagging & Search)", todo.len());
    if todo.is_empty() {
        st.set_scan_idle("");
        return;
    }

    let mut processed = 0usize;
    for chunk in todo.chunks(8) {
        if st.is_cancel_requested() {
            break;
        }

        let mut loaded_paths = Vec::new();
        let mut loaded_imgs = Vec::new();
        for p in chunk {
            let pb = Path::new(p);
            if pb.exists() {
                if let Some(img) = load_thumbnail_or_image_for_clip(pb, st) {
                    loaded_paths.push(p.clone());
                    loaded_imgs.push(img);
                }
            }
        }

        if !loaded_imgs.is_empty() {
            let vision_res = with_clip_vision(st, |clip| clip.encode_images(&loaded_imgs));
            match vision_res {
                Ok(embeds) => {
                    let tags_res = with_clip_text(st, |clip| {
                        let mut list = Vec::with_capacity(embeds.len());
                        for e in &embeds {
                            list.push(clip.classify_tags(e)?);
                        }
                        Ok(list)
                    });
                    if let Ok(tags) = tags_res {
                        for ((path, emb), tag_str) in loaded_paths
                            .iter()
                            .zip(embeds.iter())
                            .zip(tags.iter())
                        {
                            let blob = f32_vec_to_blob(emb);
                            let _ = conn.execute(
                                "INSERT OR REPLACE INTO photo_embeddings (photo_path, clip_embedding) VALUES (?, ?)",
                                params![path, blob],
                            );
                            let _ = conn.execute(
                                "UPDATE photos SET ai_tags = ? WHERE path = ?",
                                params![tag_str, path],
                            );
                        }
                    }
                }
                Err(e) => {
                    tracing::error!("Object AI batch failed: {}", e);
                }
            }
        }

        processed += chunk.len();
        let last_name = chunk
            .last()
            .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            .unwrap_or("");
        st.update_scan_progress(None, Some(processed), None, Some(last_name));
    }

    st.clear_api_cache();
    st.set_scan_idle("");
}

pub fn semantic_search(
    conn: &Connection,
    state: &AppState,
    query: &str,
    threshold: f32,
    top_k: usize,
) -> Vec<String> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }

    let emb_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM photo_embeddings", [], |r| r.get(0))
        .unwrap_or(0);
    if emb_count == 0 {
        return Vec::new();
    }

    let text_emb = match with_clip_text(state, |clip| {
        let res = clip.encode_text(&[q])?;
        Ok(res[0])
    }) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("CLIP semantic search encode error: {}", e);
            return Vec::new();
        }
    };

    let mut scored: Vec<(f32, String)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT pe.photo_path, pe.clip_embedding
         FROM photo_embeddings pe
         JOIN photos p ON pe.photo_path = p.path
         WHERE p.trashed_at IS NULL",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        }) {
            for row in rows.filter_map(Result::ok) {
                let (path, blob) = row;
                if blob.len() != 512 * 4 {
                    continue;
                }
                let mut dot = 0.0f32;
                let mut norm_sq = 0.0f32;
                for (a, chunk) in text_emb.iter().zip(blob.chunks_exact(4)) {
                    let b = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    dot += a * b;
                    norm_sq += b * b;
                }
                let sim = if norm_sq > 1e-6 {
                    dot / norm_sq.sqrt()
                } else {
                    0.0
                };
                if sim >= threshold {
                    scored.push((sim, path));
                }
            }
        }
    }

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(top_k);
    scored.into_iter().map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    #[test]
    fn test_onnx_face_and_clip_inference() {
        let cfg = AppConfig::new();
        let test_img_path = Path::new(r"D:\Anurag\Google Drive\TO1\ALL_PHOTOS\20180509_140137-COLLAGE.jpg");
        if !cfg.models_dir.exists() || !test_img_path.exists() {
            return;
        }

        let img = thumbnail::decode_image_with_orientation(test_img_path, &cfg.ffmpeg_bin)
            .expect("decode sample image");

        let mut face_engine = FaceEngine::load(&cfg).expect("load YuNet + SFace");
        let faces = face_engine.detect_and_embed(&img, 0.8).expect("detect faces");
        assert!(!faces.is_empty(), "expected faces detected in collage image");
        for f in &faces {
            assert_eq!(f.embedding.len(), 128);
            let norm: f32 = f.embedding.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-3, "SFace embedding must be L2-normalized");
        }

        let mut clip_vision = ClipVisionEngine::load(&cfg).expect("load CLIP vision");
        let img_embs = clip_vision.encode_images(&[img]).expect("encode CLIP image");
        assert_eq!(img_embs.len(), 1);
        let mut clip_text = ClipTextEngine::load(&cfg).expect("load CLIP text");
        let tags = clip_text.classify_tags(&img_embs[0]).expect("classify tags");
        assert!(!tags.is_empty(), "expected at least 1 CLIP tag on sample image");
    }
}
