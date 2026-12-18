pub mod albums;
pub mod duplicates;
pub mod memories;
pub mod metadata;
pub mod misc;
pub mod people;
pub mod photos;
pub mod places;
pub mod scan;
pub mod system;

use axum::{
    routing::{get, post},
    Router,
};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;
use crate::app_state::AppState;

pub fn build_router(state: AppState) -> Router {
    let static_dir = state.config.static_dir.clone();

    Router::new()
        // Pages & Search
        .route("/", get(misc::render_index))
        .route("/api/search/suggestions", get(misc::search_suggestions))

        // Photos
        .route("/api/photos", get(photos::list_photos))
        .route("/api/photo/favorite", post(photos::toggle_favorite))
        .route("/api/photo/refresh_if_changed", post(photos::refresh_if_changed))
        .route("/api/photo/file/*path", get(photos::serve_photo_file))
        .route("/api/photo/thumbnail/*path", get(photos::serve_photo_thumbnail))
        .route("/api/photo/open-system", post(photos::open_photo_system))
        .route("/api/photo/open-folder", post(photos::open_photo_folder))
        .route("/api/photo/refresh-metadata", post(photos::refresh_photo_metadata))
        .route("/api/photo/rename", post(photos::rename_photo))
        .route("/api/photo/fix-date-from-filename", post(photos::fix_date_from_filename))
        .route("/api/photo/crop/:face_id", get(photos::serve_face_crop))
        .route("/api/photo/faces/*path", get(photos::get_photo_faces))
        .route("/api/photo/albums/*path", get(photos::get_photo_albums))
        .route("/api/photos/copy", post(photos::copy_photos))
        .route("/api/photo/edit_metadata", post(photos::edit_metadata))
        .route("/api/photo/deep-scan", post(photos::deep_scan_photo))
        .route("/api/photo/find_missing", post(photos::find_missing_photo))
        .route("/api/photo/delete_record", post(photos::delete_photo_record))
        .route("/api/photo/refresh", post(photos::refresh_single_photo))

        // Archive & Trash & Metadata Rescan
        .route("/api/archive/move", post(metadata::archive_move))
        .route("/api/archive/restore", post(metadata::archive_restore))
        .route("/api/trash/move", post(metadata::move_to_trash))
        .route("/api/trash/restore", post(metadata::restore_from_trash))
        .route("/api/trash/empty", post(metadata::empty_trash))
        .route("/api/trash/purge", post(metadata::purge_trash))
        .route("/api/metadata/rescan", post(metadata::metadata_rescan))
        .route("/api/metadata/refresh_places", post(metadata::refresh_places))

        // Albums
        .route("/api/albums", get(albums::list_albums))
        .route("/api/albums/create", post(albums::create_album))
        .route("/api/albums/add", post(albums::add_photos))
        .route("/api/albums/remove", post(albums::remove_photos))
        .route("/api/albums/delete", post(albums::delete_album))
        .route("/api/albums/rename", post(albums::rename_album))
        .route("/api/albums/set-cover", post(albums::set_album_cover))

        // People & Faces
        .route("/api/people", get(people::list_people))
        .route("/api/people/rename", post(people::rename_person))
        .route("/api/people/unname", post(people::unname_person))
        .route("/api/people/delete", post(people::delete_person))
        .route("/api/people/set-cover", post(people::set_person_cover))
        .route("/api/people/:person_id/faces", get(people::get_person_faces))
        .route("/api/people/merge", post(people::merge_people))
        .route("/api/faces/edit-tag", post(people::edit_face_tag))
        .route("/api/faces/add_to_video", post(people::add_person_to_video))
        .route("/api/faces/add_manual", post(people::add_manual_face))
        .route("/api/faces/delete", post(people::delete_face))
        .route("/api/faces/rescan", post(people::rescan_faces))
        .route("/api/faces/force_cluster", post(people::force_cluster))
        .route("/api/faces/safe_rescan", post(people::safe_rescan_faces))
        .route("/api/faces/training_pairs", get(people::get_training_pairs))
        .route("/api/scan/reevaluate_faces", post(people::reevaluate_faces))

        // Places
        .route("/api/places", get(places::get_places))
        .route("/api/places/map_data", get(places::get_places_map_data))
        .route("/api/places/rework_grouping", post(places::rework_places_grouping))

        // Duplicates
        .route("/api/duplicates", get(duplicates::get_duplicates))
        .route("/api/duplicates/resolve", post(duplicates::resolve_duplicates))

        // Memories & Hero AI
        .route("/api/memories/curated", get(memories::api_memories_curated))
        .route("/api/memories/on_this_day", get(memories::api_memories_on_this_day))
        .route("/api/memories/welcome", get(memories::api_memories_welcome))
        .route("/api/memories/collections", get(memories::api_memories_collections))
        .route("/api/memories/hero/blacklist", post(memories::api_hero_blacklist))
        .route("/api/memories/hero/scan_more", post(memories::api_hero_scan_more))

        // Scan & Cache
        .route("/api/scan", post(scan::start_scan))
        .route("/api/scan_directory", post(scan::start_scan))
        .route("/api/scan/status", get(scan::get_scan_status))
        .route("/api/scan/cancel", post(scan::cancel_scan))
        .route("/api/scan/track_moved", post(scan::track_moved))
        .route("/api/cache/rebuild", post(scan::rebuild_cache))
        .route("/api/scan/hero-ai", post(scan::scan_hero_ai))
        .route("/api/scan/object-ai", post(scan::scan_object_ai))

        // Settings, Stats, Export/Import, OS Tools
        .route("/api/settings", get(system::get_settings).post(system::update_settings))
        .route("/api/settings/scan-folder", post(system::set_scan_folder))
        .route("/api/settings/hero_overrides", get(system::get_hero_overrides))
        .route("/api/settings/hero_override", post(system::set_hero_override))
        .route("/api/settings/hero_scenic_photos", get(system::get_hero_scenic_photos))
        .route("/api/settings/hero_all_photos", get(system::get_hero_all_photos))
        .route("/api/settings/browse_directory", get(system::browse_directory))
        .route("/api/settings/validate-folder", post(system::validate_folder))
        .route("/api/stats", get(system::get_stats))
        .route("/api/stats/heatmap", get(system::stats_heatmap))
        .route("/api/stats/calendar", get(system::stats_calendar))
        .route("/api/data/export", get(system::export_cache))
        .route("/api/data/import", post(system::import_cache))
        .route("/api/data/delete_all", post(system::delete_all_data))
        .route("/api/system/update", post(system::system_update))

        .nest_service("/static", ServeDir::new(static_dir))
        .layer(CorsLayer::permissive())
        .with_state(state)
}
