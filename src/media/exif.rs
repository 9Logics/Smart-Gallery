use std::io::Write;
use std::path::Path;
use chrono::{Local, NaiveDateTime, TimeZone};
use img_parts::jpeg::Jpeg;
use img_parts::png::Png;
use img_parts::webp::WebP;
use img_parts::ImageEXIF;
use nom_exif::{EntryValue, ExifIter, ExifTag, MediaParser, MediaSource};

#[derive(Default, Debug, Clone)]
pub struct ParsedExif {
    pub date_taken: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub f_stop: Option<f64>,
    pub exposure_time: Option<String>,
    pub focal_length: Option<f64>,
    pub iso: Option<i64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub orientation: u16,
}

fn entry_to_f64(val: &EntryValue) -> Option<f64> {
    match val {
        EntryValue::URational(r) if r.1 != 0 => Some(r.as_float()),
        EntryValue::IRational(r) if r.1 != 0 => Some(r.as_float()),
        EntryValue::F32(v) => Some(*v as f64),
        EntryValue::F64(v) => Some(*v),
        EntryValue::U8(v) => Some(*v as f64),
        EntryValue::U16(v) => Some(*v as f64),
        EntryValue::U32(v) => Some(*v as f64),
        EntryValue::I16(v) => Some(*v as f64),
        EntryValue::I32(v) => Some(*v as f64),
        EntryValue::Text(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn entry_to_i64(val: &EntryValue) -> Option<i64> {
    match val {
        EntryValue::U8(v) => Some(*v as i64),
        EntryValue::U16(v) => Some(*v as i64),
        EntryValue::U32(v) => Some(*v as i64),
        EntryValue::U64(v) => Some(*v as i64),
        EntryValue::I8(v) => Some(*v as i64),
        EntryValue::I16(v) => Some(*v as i64),
        EntryValue::I32(v) => Some(*v as i64),
        EntryValue::I64(v) => Some(*v),
        EntryValue::U16Array(arr) => arr.first().map(|v| *v as i64),
        EntryValue::U32Array(arr) => arr.first().map(|v| *v as i64),
        EntryValue::Text(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn entry_to_datetime_str(val: &EntryValue) -> Option<String> {
    match val {
        EntryValue::Time(dt) => Some(dt.format("%Y-%m-%d %H:%M:%S").to_string()),
        EntryValue::NaiveDateTime(ndt) => Some(ndt.format("%Y-%m-%d %H:%M:%S").to_string()),
        EntryValue::Text(s) => {
            let trimmed = s.trim().trim_end_matches('\0');
            if let Ok(ndt) = NaiveDateTime::parse_from_str(trimmed, "%Y:%m:%d %H:%M:%S") {
                return Some(ndt.format("%Y-%m-%d %H:%M:%S").to_string());
            }
            if let Ok(ndt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
                return Some(ndt.format("%Y-%m-%d %H:%M:%S").to_string());
            }
            None
        }
        _ => None,
    }
}

pub fn extract_exif(path: &Path) -> ParsedExif {
    let mut parsed = ParsedExif {
        orientation: 1,
        ..Default::default()
    };

    let ms = match MediaSource::file_path(path) {
        Ok(s) => s,
        Err(_) => return parsed,
    };

    if !ms.has_exif() {
        return parsed;
    }

    let mut parser = MediaParser::new();
    let iter: ExifIter = match parser.parse(ms) {
        Ok(it) => it,
        Err(_) => return parsed,
    };

    // Extract GPS via nom-exif typed helper
    if let Ok(Some(gps)) = iter.parse_gps_info() {
        if gps.latitude.0 .1 != 0 && gps.longitude.0 .1 != 0 {
            let mut lat = gps.latitude.0.as_float()
                + gps.latitude.1.as_float() / 60.0
                + gps.latitude.2.as_float() / 3600.0;
            if gps.latitude_ref == 'S' || gps.latitude_ref == 's' {
                lat = -lat;
            }
            let mut lon = gps.longitude.0.as_float()
                + gps.longitude.1.as_float() / 60.0
                + gps.longitude.2.as_float() / 3600.0;
            if gps.longitude_ref == 'W' || gps.longitude_ref == 'w' {
                lon = -lon;
            }
            if lat.is_finite() && lon.is_finite() && (lat != 0.0 || lon != 0.0) {
                parsed.latitude = Some(lat);
                parsed.longitude = Some(lon);
            }
        }
    }

    for entry in iter {
        if let (Some(tag), Some(value)) = (entry.tag(), entry.get_value()) {
            match tag {
                ExifTag::DateTimeOriginal => {
                    if let Some(dt) = entry_to_datetime_str(value) {
                        parsed.date_taken = Some(dt);
                    }
                }
                ExifTag::CreateDate | ExifTag::ModifyDate => {
                    if parsed.date_taken.is_none() {
                        if let Some(dt) = entry_to_datetime_str(value) {
                            parsed.date_taken = Some(dt);
                        }
                    }
                }
                ExifTag::Make => {
                    let s = value.to_string().trim().trim_end_matches('\0').to_string();
                    if !s.is_empty() {
                        parsed.camera_make = Some(s);
                    }
                }
                ExifTag::Model => {
                    let s = value.to_string().trim().trim_end_matches('\0').to_string();
                    if !s.is_empty() {
                        parsed.camera_model = Some(s);
                    }
                }
                ExifTag::FNumber => {
                    if let Some(v) = entry_to_f64(value) {
                        if v.is_finite() && v > 0.0 {
                            parsed.f_stop = Some((v * 10.0).round() / 10.0);
                        }
                    }
                }
                ExifTag::ExposureTime => {
                    match value {
                        EntryValue::URational(r) if r.1 > 0 => {
                            if r.0 == 1 {
                                parsed.exposure_time = Some(format!("1/{}", r.1));
                            } else {
                                let v = (r.as_float() * 1000.0).round() / 1000.0;
                                parsed.exposure_time = Some(format!("{}", v));
                            }
                        }
                        _ => {
                            let s = value.to_string().trim().to_string();
                            if !s.is_empty() {
                                parsed.exposure_time = Some(s);
                            }
                        }
                    }
                }
                ExifTag::FocalLength => {
                    if let Some(v) = entry_to_f64(value) {
                        if v.is_finite() && v > 0.0 {
                            parsed.focal_length = Some((v * 10.0).round() / 10.0);
                        }
                    }
                }
                ExifTag::ISOSpeedRatings => {
                    parsed.iso = entry_to_i64(value);
                }
                ExifTag::Orientation => {
                    if let Some(o) = entry_to_i64(value) {
                        if (1..=8).contains(&o) {
                            parsed.orientation = o as u16;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    parsed
}

pub fn file_date_fallback(path: &Path) -> String {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut earliest = None;
        if let Ok(ct) = meta.created() {
            earliest = Some(ct);
        }
        if let Ok(mt) = meta.modified() {
            earliest = Some(match earliest {
                Some(c) if c < mt => c,
                _ => mt,
            });
        }
        if let Some(st) = earliest {
            let dt: chrono::DateTime<Local> = st.into();
            return dt.format("%Y-%m-%d %H:%M:%S").to_string();
        }
    }
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Builds a minimal valid TIFF/EXIF payload with DateTime, DateTimeOriginal, and CreateDate.
fn build_minimal_exif_tiff(exif_date_20: &[u8; 20]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(140);
    // TIFF Header (Little Endian): II, 42, offset 8
    buf.extend_from_slice(b"II");
    buf.extend_from_slice(&42u16.to_le_bytes());
    buf.extend_from_slice(&8u32.to_le_bytes());

    // IFD0 at offset 8: 2 entries -> 2 + 2*12 + 4 = 30 bytes -> ends at offset 38
    buf.extend_from_slice(&2u16.to_le_bytes());
    // Entry 1: Tag 0x0132 (ModifyDate / DateTime), type 2 (ASCII), count 20, offset 68
    buf.extend_from_slice(&0x0132u16.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&20u32.to_le_bytes());
    buf.extend_from_slice(&68u32.to_le_bytes());
    // Entry 2: Tag 0x8769 (ExifIFDPointer), type 4 (LONG), count 1, offset 38
    buf.extend_from_slice(&0x8769u16.to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&38u32.to_le_bytes());
    // Next IFD offset = 0
    buf.extend_from_slice(&0u32.to_le_bytes());

    // ExifIFD at offset 38: 2 entries -> 2 + 2*12 + 4 = 30 bytes -> ends at offset 68
    buf.extend_from_slice(&2u16.to_le_bytes());
    // Entry 1: Tag 0x9003 (DateTimeOriginal), type 2 (ASCII), count 20, offset 68
    buf.extend_from_slice(&0x9003u16.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&20u32.to_le_bytes());
    buf.extend_from_slice(&68u32.to_le_bytes());
    // Entry 2: Tag 0x9004 (CreateDate), type 2 (ASCII), count 20, offset 68
    buf.extend_from_slice(&0x9004u16.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&20u32.to_le_bytes());
    buf.extend_from_slice(&68u32.to_le_bytes());
    // Next IFD offset = 0
    buf.extend_from_slice(&0u32.to_le_bytes());

    // Offset 68: 20-byte ASCII date string
    buf.extend_from_slice(exif_date_20);
    buf
}

fn patch_tiff_date_tags(tiff: &mut [u8], exif_date_20: &[u8; 20]) -> bool {
    if tiff.len() < 8 {
        return false;
    }
    let le = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return false,
    };
    let read_u16 = |b: &[u8]| -> u16 {
        if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    };
    let read_u32 = |b: &[u8]| -> u32 {
        if le {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        }
    };

    if read_u16(&tiff[2..4]) != 42 {
        return false;
    }
    let ifd0_off = read_u32(&tiff[4..8]) as usize;
    let mut patched_any = false;
    let mut exif_ifd_off = None;

    let mut patch_ifd = |tiff_slice: &mut [u8], off: usize, subifd_out: &mut Option<usize>| {
        if off + 2 > tiff_slice.len() {
            return;
        }
        let count = read_u16(&tiff_slice[off..off + 2]) as usize;
        for i in 0..count {
            let e_off = off + 2 + i * 12;
            if e_off + 12 > tiff_slice.len() {
                break;
            }
            let tag = read_u16(&tiff_slice[e_off..e_off + 2]);
            let dtype = read_u16(&tiff_slice[e_off + 2..e_off + 4]);
            let dcount = read_u32(&tiff_slice[e_off + 4..e_off + 8]);
            let val_off = read_u32(&tiff_slice[e_off + 8..e_off + 12]) as usize;

            if tag == 0x8769 {
                *subifd_out = Some(val_off);
            } else if matches!(tag, 0x0132 | 0x9003 | 0x9004) && dtype == 2 && dcount >= 19 {
                if val_off + 20 <= tiff_slice.len() {
                    tiff_slice[val_off..val_off + 20].copy_from_slice(exif_date_20);
                    patched_any = true;
                }
            }
        }
    };

    patch_ifd(tiff, ifd0_off, &mut exif_ifd_off);
    if let Some(sub) = exif_ifd_off {
        let mut dummy = None;
        patch_ifd(tiff, sub, &mut dummy);
    }
    patched_any
}

fn write_exif_date_lossless(photo_path: &Path, exif_date: &str) {
    let ext = photo_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
        return;
    }

    let mut date_20 = [0u8; 20];
    let bytes = exif_date.as_bytes();
    if bytes.len() < 19 {
        return;
    }
    date_20[..19].copy_from_slice(&bytes[..19]);
    date_20[19] = 0;

    let Ok(raw_bytes) = std::fs::read(photo_path) else {
        return;
    };

    let build_or_patch = |existing: Option<&[u8]>| -> img_parts::Bytes {
        if let Some(ex) = existing {
            let mut copy = ex.to_vec();
            if patch_tiff_date_tags(&mut copy, &date_20) {
                return copy.into();
            }
        }
        build_minimal_exif_tiff(&date_20).into()
    };

    match ext.as_str() {
        "jpg" | "jpeg" => {
            if let Ok(mut jpeg) = Jpeg::from_bytes(raw_bytes.into()) {
                let new_exif = build_or_patch(jpeg.exif().as_deref());
                jpeg.set_exif(Some(new_exif));
                let mut out = Vec::new();
                if jpeg.encoder().write_to(&mut out).is_ok() {
                    if let Ok(mut f) = std::fs::File::create(photo_path) {
                        let _ = f.write_all(&out);
                    }
                }
            }
        }
        "png" => {
            if let Ok(mut png) = Png::from_bytes(raw_bytes.into()) {
                let new_exif = build_or_patch(png.exif().as_deref());
                png.set_exif(Some(new_exif));
                let mut out = Vec::new();
                if png.encoder().write_to(&mut out).is_ok() {
                    if let Ok(mut f) = std::fs::File::create(photo_path) {
                        let _ = f.write_all(&out);
                    }
                }
            }
        }
        "webp" => {
            if let Ok(mut webp) = WebP::from_bytes(raw_bytes.into()) {
                let new_exif = build_or_patch(webp.exif().as_deref());
                webp.set_exif(Some(new_exif));
                let mut out = Vec::new();
                if webp.encoder().write_to(&mut out).is_ok() {
                    if let Ok(mut f) = std::fs::File::create(photo_path) {
                        let _ = f.write_all(&out);
                    }
                }
            }
        }
        _ => {}
    }
}

pub fn save_date_to_file_and_system(photo_path: &Path, new_date_str: &str) {
    let trimmed = new_date_str.trim();
    if trimmed.is_empty() {
        return;
    }

    let Ok(ndt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") else {
        tracing::warn!("Could not parse date '{}' for system timestamp update", trimmed);
        return;
    };

    let exif_date_str = ndt.format("%Y:%m:%d %H:%M:%S").to_string();
    write_exif_date_lossless(photo_path, &exif_date_str);

    // Update Windows file creation/access/modification timestamps cleanly
    let Some(local_dt) = Local.from_local_datetime(&ndt).single() else {
        return;
    };
    let unix_secs = local_dt.timestamp();
    let filetime_ticks: i64 = (unix_secs + 11_644_473_600) * 10_000_000;
    let ft = windows_sys::Win32::Foundation::FILETIME {
        dwLowDateTime: (filetime_ticks as u64 & 0xFFFF_FFFF) as u32,
        dwHighDateTime: ((filetime_ticks as u64) >> 32) as u32,
    };

    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, SetFileTime, FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_WRITE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let wide: Vec<u16> = photo_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            FILE_GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        );
        if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
            let _ = SetFileTime(handle, &ft, &ft, &ft);
            let _ = CloseHandle(handle);
        }
    }
}
