use image::{imageops::FilterType, DynamicImage, GrayImage};

/// Computes the discrete 4-neighbor Laplacian variance on an 8-bit grayscale image.
pub fn laplacian_variance_luma(gray: &GrayImage) -> Option<f64> {
    let (width, height) = gray.dimensions();
    if width < 3 || height < 3 {
        return None;
    }

    let raw = gray.as_raw();
    let stride = width as usize;
    let count = ((width - 2) * (height - 2)) as usize;
    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;

    for y in 1..(height as usize - 1) {
        let row = y * stride;
        let prev = (y - 1) * stride;
        let next = (y + 1) * stride;
        for x in 1..(stride - 1) {
            let center = raw[row + x] as f64;
            let top = raw[prev + x] as f64;
            let bottom = raw[next + x] as f64;
            let left = raw[row + x - 1] as f64;
            let right = raw[row + x + 1] as f64;
            let lap = top + bottom + left + right - 4.0 * center;
            sum += lap;
            sum_sq += lap * lap;
        }
    }

    let n = count as f64;
    let mean = sum / n;
    Some((sum_sq / n) - (mean * mean))
}

/// Checks hero-banner aesthetic quality in memory:
/// - Mean luminance in 40..=230
/// - Luminance standard deviation >= 30.0
/// - Laplacian sharpness variance >= 150.0
pub fn is_aesthetic_scenic(img: &DynamicImage) -> bool {
    let resized = if img.width() > 360 || img.height() > 360 {
        img.resize(360, 360, FilterType::Triangle)
    } else {
        img.clone()
    };
    let gray = resized.to_luma8();
    let raw = gray.as_raw();
    if raw.is_empty() {
        return false;
    }

    let n = raw.len() as f64;
    let sum: f64 = raw.iter().map(|&p| p as f64).sum();
    let mean = sum / n;
    if !(40.0..=230.0).contains(&mean) {
        return false;
    }

    let var: f64 = raw
        .iter()
        .map(|&p| {
            let d = (p as f64) - mean;
            d * d
        })
        .sum::<f64>()
        / n;
    let std_dev = var.sqrt();
    if std_dev < 30.0 {
        return false;
    }

    laplacian_variance_luma(&gray)
        .map(|lap_var| lap_var >= 150.0)
        .unwrap_or(false)
}
