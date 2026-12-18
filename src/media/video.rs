use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use anyhow::{anyhow, Result};
use chrono::{DateTime, Local};
use regex::Regex;
use serde::Deserialize;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Default, Debug, Clone)]
pub struct VideoMetadata {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub duration: Option<f64>,
    pub video_codec: Option<String>,
    pub date_taken: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Deserialize)]
struct FfprobeOutput {
    streams: Option<Vec<FfprobeStream>>,
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    duration: Option<String>,
    tags: Option<serde_json::Value>,
    side_data_list: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    tags: Option<serde_json::Value>,
}

fn re_iso6709() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"([+-]\d+\.\d+)([+-]\d+\.\d+)").unwrap())
}

fn parse_fraction(s: &str) -> Option<f64> {
    if let Some((a, b)) = s.split_once('/') {
        let num = a.trim().parse::<f64>().ok()?;
        let den = b.trim().parse::<f64>().ok()?;
        if den > 0.0 {
            Some(num / den)
        } else {
            None
        }
    } else {
        s.trim().parse::<f64>().ok()
    }
}

fn parse_iso_location(s: &str) -> Option<(f64, f64)> {
    let caps = re_iso6709().captures(s)?;
    let lat = caps[1].parse::<f64>().ok()?;
    let lon = caps[2].parse::<f64>().ok()?;
    if lat.is_finite() && lon.is_finite() && (lat != 0.0 || lon != 0.0) {
        Some((lat, lon))
    } else {
        None
    }
}

fn parse_creation_time(s: &str) -> Option<String> {
    let t = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        let local_dt: DateTime<Local> = dt.into();
        return Some(local_dt.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S") {
        return Some(ndt.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    None
}

fn scan_mp4_xyz_gps(video_path: &Path) -> Option<(f64, f64)> {
    let mut f = std::fs::File::open(video_path).ok()?;
    let size = f.metadata().ok()?.len() as usize;
    let chunk = size.min(2048 * 1024);

    let mut data = vec![0u8; chunk];
    f.read_exact(&mut data).ok()?;

    if size > chunk {
        let seek_pos = (size - chunk) as u64;
        if f.seek(SeekFrom::Start(seek_pos)).is_ok() {
            let mut tail = vec![0u8; chunk];
            if f.read_exact(&mut tail).is_ok() {
                data.extend_from_slice(&tail);
            }
        }
    }

    let needles: [&[u8]; 2] = [&[0xa9, b'x', b'y', b'z'], &[0xc2, 0xa9, b'x', b'y', b'z']];
    for needle in needles {
        if let Some(pos) = data.windows(needle.len()).position(|w| w == needle) {
            let start = pos + needle.len();
            let end = (start + 50).min(data.len());
            let block = String::from_utf8_lossy(&data[start..end]);
            if let Some(coords) = parse_iso_location(&block) {
                return Some(coords);
            }
        }
    }
    None
}

pub fn extract_video_metadata(video_path: &Path, ffprobe_bin: &Path) -> VideoMetadata {
    let mut meta = VideoMetadata::default();

    if ffprobe_bin.exists() {
        let out = Command::new(ffprobe_bin)
            .args([
                "-v",
                "quiet",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(video_path)
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        if let Ok(output) = out {
            if output.status.success() {
                if let Ok(parsed) = serde_json::from_slice::<FfprobeOutput>(&output.stdout) {
                    if let Some(fmt) = parsed.format {
                        if let Some(dur) = fmt.duration.as_deref().and_then(|d| d.parse::<f64>().ok()) {
                            meta.duration = Some((dur * 100.0).round() / 100.0);
                        }
                        if let Some(tags) = fmt.tags {
                            for key in ["creation_time", "com.apple.quicktime.creationdate"] {
                                if let Some(s) = tags.get(key).and_then(|v| v.as_str()) {
                                    if let Some(dt) = parse_creation_time(s) {
                                        meta.date_taken = Some(dt);
                                        break;
                                    }
                                }
                            }
                            for key in ["location", "location-eng", "com.apple.quicktime.location.ISO6709"] {
                                if let Some(s) = tags.get(key).and_then(|v| v.as_str()) {
                                    if let Some((lat, lon)) = parse_iso_location(s) {
                                        meta.latitude = Some(lat);
                                        meta.longitude = Some(lon);
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    if let Some(streams) = parsed.streams {
                        if let Some(vs) = streams
                            .iter()
                            .find(|s| s.codec_type.as_deref() == Some("video"))
                        {
                            let mut w = vs.width;
                            let mut h = vs.height;
                            let mut rotation = 0i64;

                            if let Some(ref tags) = vs.tags {
                                if let Some(rot_str) = tags.get("rotate").and_then(|v| v.as_str()) {
                                    rotation = rot_str.parse::<i64>().unwrap_or(0);
                                }
                                if meta.date_taken.is_none() {
                                    if let Some(ct) = tags.get("creation_time").and_then(|v| v.as_str()) {
                                        meta.date_taken = parse_creation_time(ct);
                                    }
                                }
                            }
                            if let Some(ref sdl) = vs.side_data_list {
                                for sd in sdl {
                                    if let Some(r) = sd.get("rotation").and_then(|v| v.as_i64()) {
                                        rotation = r;
                                    }
                                }
                            }
                            if rotation.abs() == 90 || rotation.abs() == 270 {
                                std::mem::swap(&mut w, &mut h);
                            }
                            meta.width = w;
                            meta.height = h;
                            meta.video_codec = vs.codec_name.as_ref().map(|c| c.to_uppercase());

                            if let Some(fps_str) = vs.avg_frame_rate.as_deref().or(vs.r_frame_rate.as_deref()) {
                                if let Some(f) = parse_fraction(fps_str) {
                                    if f > 0.0 && f < 1000.0 {
                                        meta.fps = Some((f * 100.0).round() / 100.0);
                                    }
                                }
                            }
                            if meta.duration.is_none() {
                                if let Some(d) = vs.duration.as_deref().and_then(|x| x.parse::<f64>().ok()) {
                                    meta.duration = Some((d * 100.0).round() / 100.0);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if meta.latitude.is_none() || meta.longitude.is_none() {
        if let Some((lat, lon)) = scan_mp4_xyz_gps(video_path) {
            meta.latitude = Some(lat);
            meta.longitude = Some(lon);
        }
    }

    meta
}

pub fn extract_video_frame(video_path: &Path, output_thumb: &Path, ffmpeg_bin: &Path) -> Result<()> {
    if output_thumb.exists() {
        return Ok(());
    }

    if let Some(parent) = output_thumb.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    // Try 1.0s seek first for speed, fall back to 0.0s for short clips (<1s)
    for seek in ["00:00:01", "00:00:00"] {
        let status = Command::new(ffmpeg_bin)
            .args([
                "-y",
                "-v",
                "error",
                "-ss",
                seek,
                "-i",
            ])
            .arg(video_path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=360:360:force_original_aspect_ratio=decrease",
                "-vcodec",
                "libwebp",
                "-q:v",
                "80",
            ])
            .arg(output_thumb)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;

        if status.success() && output_thumb.exists() {
            return Ok(());
        }
    }

    Err(anyhow!("FFmpeg failed to extract frame from {:?}", video_path))
}

/// Extracts a raw video frame as a `DynamicImage` (used by face detection on videos).
pub fn decode_video_frame_image(video_path: &Path, ffmpeg_bin: &Path) -> Result<image::DynamicImage> {
    for seek in ["00:00:01", "00:00:00"] {
        let output = Command::new(ffmpeg_bin)
            .args(["-y", "-v", "error", "-ss", seek, "-i"])
            .arg(video_path)
            .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "bmp", "pipe:1"])
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;

        if output.status.success() && !output.stdout.is_empty() {
            if let Ok(img) = image::load_from_memory_with_format(&output.stdout, image::ImageFormat::Bmp) {
                return Ok(img);
            }
        }
    }
    Err(anyhow!("FFmpeg failed to decode frame from {:?}", video_path))
}
