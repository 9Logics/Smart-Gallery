use std::io::Cursor;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use anyhow::{anyhow, Result};
use image::{imageops::FilterType, DynamicImage, ImageFormat};
use crate::media::exif::extract_exif;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Minimal self-contained MD5 implementation (RFC 1321) matching Python `hashlib.md5`.
pub fn md5_hex(input: &[u8]) -> String {
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64) * 8;

    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0x00);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a: u32 = 0x67452301;
    let mut b: u32 = 0xefcdab89;
    let mut c: u32 = 0x98badcfe;
    let mut d: u32 = 0x10325476;

    let s = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];

    let k: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes(chunk[i * 4..(i + 1) * 4].try_into().unwrap());
        }

        let mut aa = a;
        let mut bb = b;
        let mut cc = c;
        let mut dd = d;

        for i in 0..64 {
            let (f, g) = if i < 16 {
                ((bb & cc) | (!bb & dd), i)
            } else if i < 32 {
                ((dd & bb) | (!dd & cc), (5 * i + 1) % 16)
            } else if i < 48 {
                (bb ^ cc ^ dd, (3 * i + 5) % 16)
            } else {
                (cc ^ (bb | !dd), (7 * i) % 16)
            };

            let temp = dd;
            dd = cc;
            cc = bb;
            bb = bb.wrapping_add(
                aa.wrapping_add(f)
                    .wrapping_add(k[i])
                    .wrapping_add(m[g])
                    .rotate_left(s[i]),
            );
            aa = temp;
        }

        a = a.wrapping_add(aa);
        b = b.wrapping_add(bb);
        c = c.wrapping_add(cc);
        d = d.wrapping_add(dd);
    }

    [a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes(), d.to_le_bytes()]
        .concat()
        .iter()
        .map(|byte| format!("{:02x}", byte))
        .collect()
}

pub fn get_thumbnail_path(photo_path: &str, thumbnails_dir: &Path) -> PathBuf {
    let hex = md5_hex(photo_path.as_bytes());
    thumbnails_dir.join(format!("{}.webp", hex))
}

pub fn apply_exif_orientation(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

pub fn decode_heic_via_ffmpeg(path: &Path, ffmpeg_bin: &Path) -> Result<DynamicImage> {
    if !ffmpeg_bin.exists() {
        return Err(anyhow!("ffmpeg.exe not found at {:?}", ffmpeg_bin));
    }
    let output = Command::new(ffmpeg_bin)
        .args(["-y", "-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "bmp", "pipe:1"])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;

    if !output.status.success() || output.stdout.is_empty() {
        return Err(anyhow!("FFmpeg failed to decode HEIC/HEIF: {:?}", path));
    }
    let img = image::load_from_memory_with_format(&output.stdout, ImageFormat::Bmp)?;
    Ok(img)
}

pub fn decode_image_with_orientation(path: &Path, ffmpeg_bin: &Path) -> Result<DynamicImage> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "heic" || ext == "heif" {
        return decode_heic_via_ffmpeg(path, ffmpeg_bin);
    }

    let img = image::open(path)?;
    let exif = extract_exif(path);
    Ok(apply_exif_orientation(img, exif.orientation))
}

pub fn generate_image_thumbnail(photo_path: &Path, thumb_path: &Path, ffmpeg_bin: &Path) -> Result<()> {
    if thumb_path.exists() {
        return Ok(());
    }

    if let Some(parent) = thumb_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let img = decode_image_with_orientation(photo_path, ffmpeg_bin)?;
    let thumb = img.resize(360, 360, FilterType::Triangle);
    let rgb_or_rgba = DynamicImage::ImageRgb8(thumb.to_rgb8());
    rgb_or_rgba.save_with_format(thumb_path, ImageFormat::WebP)?;
    Ok(())
}

pub fn encode_jpeg_bytes(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = img.to_rgb8();
    let mut buf = Cursor::new(Vec::new());
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
    encoder.encode_image(&rgb)?;
    Ok(buf.into_inner())
}
