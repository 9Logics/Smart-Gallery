use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Photo {
    pub path: String,
    pub filename: String,
    pub date_taken: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub file_type: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub place_name: Option<String>,
    pub hash: Option<String>,
    pub trashed_at: Option<String>,
    pub archived_at: Option<String>,
    pub is_favorite: bool,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub f_stop: Option<f64>,
    pub exposure_time: Option<String>,
    pub focal_length: Option<f64>,
    pub iso: Option<i64>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub ai_tags: Option<String>,
    pub full_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_strict_match: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub cover_face_id: Option<i64>,
    pub face_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub cover_photo_path: Option<String>,
    pub video_count: i64,
    pub image_count: i64,
    pub total_count: i64,
    pub photo_count: i64,
}
