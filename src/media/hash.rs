use std::path::Path;
use anyhow::Result;
use image::{DynamicImage, imageops::FilterType};

/// Computes Python-compatible 8x8 horizontal difference perceptual hash (dHash),
/// returned as a 16-character lowercase hex string.
pub fn compute_dhash_from_image(img: &DynamicImage) -> String {
    let gray = img.grayscale().resize_exact(9, 8, FilterType::Triangle).into_luma8();
    let pixels = gray.as_raw();

    let mut hex_out = String::with_capacity(16);
    let mut decimal_val: u8 = 0;

    for row in 0..8 {
        for col in 0..8 {
            let left = pixels[row * 9 + col];
            let right = pixels[row * 9 + col + 1];
            let idx = row * 8 + col;
            if left > right {
                decimal_val |= 1 << (idx % 8);
            }
            if idx % 8 == 7 {
                hex_out.push_str(&format!("{:02x}", decimal_val));
                decimal_val = 0;
            }
        }
    }
    hex_out
}

pub fn compute_dhash(path: &Path) -> Result<String> {
    let img = image::open(path)?;
    Ok(compute_dhash_from_image(&img))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Luma};

    #[test]
    fn test_dhash_deterministic_gradient() {
        let mut buf: ImageBuffer<Luma<u8>, Vec<u8>> = ImageBuffer::new(18, 16);
        for y in 0..16 {
            for x in 0..18 {
                buf.put_pixel(x, y, Luma([255u8 - (x as u8 * 14)]));
            }
        }
        let img = DynamicImage::ImageLuma8(buf);
        let h1 = compute_dhash_from_image(&img);
        let h2 = compute_dhash_from_image(&img);
        assert_eq!(h1.len(), 16);
        assert_eq!(h1, h2);
        // Strictly decreasing left->right means every bit is 1 -> all "ff"
        assert_eq!(h1, "ffffffffffffffff");
    }
}
