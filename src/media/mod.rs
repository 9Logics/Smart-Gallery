pub mod exif;
pub mod geocode;
pub mod hash;
pub mod scanner;
pub mod thumbnail;
pub mod video;

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SUPPORTED_IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "bmp", "tiff", "tif", "heic", "heif",
];
pub const SUPPORTED_VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "hevc",
];

pub fn is_video_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| SUPPORTED_VIDEO_EXTS.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_supported_media(path: &Path) -> (bool, bool) {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_lowercase();
        let is_img = SUPPORTED_IMAGE_EXTS.contains(&lower.as_str());
        let is_vid = SUPPORTED_VIDEO_EXTS.contains(&lower.as_str());
        (is_img, is_vid)
    } else {
        (false, false)
    }
}

#[derive(Default, Debug, Clone)]
pub struct FullMediaMetadata {
    pub is_video: bool,
    pub date_taken: Option<String>,
    pub width: i64,
    pub height: i64,
    pub size: i64,
    pub file_type: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub hash: String,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub f_stop: Option<f64>,
    pub exposure_time: Option<String>,
    pub focal_length: Option<f64>,
    pub iso: Option<i64>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
}

pub fn extract_full_media_metadata(
    path: &Path,
    thumbnails_dir: &Path,
    ffmpeg_bin: &Path,
    ffprobe_bin: &Path,
) -> FullMediaMetadata {
    let mut out = FullMediaMetadata::default();
    let is_video = is_video_path(path);
    out.is_video = is_video;
    out.size = std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);
    out.file_type = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_uppercase();

    let path_str = path.to_string_lossy().to_string();
    let thumb_path = thumbnail::get_thumbnail_path(&path_str, thumbnails_dir);

    if is_video {
        let _ = video::extract_video_frame(path, &thumb_path, ffmpeg_bin);
        if thumb_path.exists() {
            if let Ok(h) = hash::compute_dhash(&thumb_path) {
                out.hash = h;
            }
        }
        let vmeta = video::extract_video_metadata(path, ffprobe_bin);
        out.width = vmeta.width.unwrap_or(0);
        out.height = vmeta.height.unwrap_or(0);
        out.fps = vmeta.fps;
        out.duration = vmeta.duration;
        out.video_codec = vmeta.video_codec;
        out.date_taken = vmeta.date_taken;
        out.latitude = vmeta.latitude;
        out.longitude = vmeta.longitude;

        if (out.width == 0 || out.height == 0) && thumb_path.exists() {
            if let Ok((tw, th)) = image::image_dimensions(&thumb_path) {
                out.width = tw as i64;
                out.height = th as i64;
            }
        }
    } else {
        let ex = exif::extract_exif(path);
        out.date_taken = ex.date_taken;
        out.camera_make = ex.camera_make;
        out.camera_model = ex.camera_model;
        out.f_stop = ex.f_stop;
        out.exposure_time = ex.exposure_time;
        out.focal_length = ex.focal_length;
        out.iso = ex.iso;
        out.latitude = ex.latitude;
        out.longitude = ex.longitude;

        if let Ok(decoded) = thumbnail::decode_image_with_orientation(path, ffmpeg_bin) {
            out.width = decoded.width() as i64;
            out.height = decoded.height() as i64;
            out.hash = hash::compute_dhash_from_image(&decoded);

            // Generate thumbnail while decoded image is already in memory!
            if !thumb_path.exists() {
                if let Some(parent) = thumb_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let thumb = decoded.resize(360, 360, image::imageops::FilterType::Triangle);
                let _ = image::DynamicImage::ImageRgb8(thumb.to_rgb8())
                    .save_with_format(&thumb_path, image::ImageFormat::WebP);
            }
        } else if let Ok((w, h)) = image::image_dimensions(path) {
            if matches!(ex.orientation, 5 | 6 | 7 | 8) {
                out.width = h as i64;
                out.height = w as i64;
            } else {
                out.width = w as i64;
                out.height = h as i64;
            }
        }
    }

    if out.date_taken.is_none() {
        out.date_taken = Some(exif::file_date_fallback(path));
    }

    out
}

/// Resolves a Windows `.lnk` file's TargetPath using PowerShell COM cleanly (hidden window).
pub fn resolve_shortcut_target(lnk_path: &Path) -> Option<PathBuf> {
    let p_str = lnk_path.to_string_lossy().replace('\'', "''");
    let cmd = format!(
        "(New-Object -ComObject WScript.Shell).CreateShortcut('{}').TargetPath",
        p_str
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &cmd])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let target = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if target.is_empty() {
        None
    } else {
        Some(PathBuf::from(target))
    }
}
