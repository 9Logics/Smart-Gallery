use anyhow::{anyhow, Context, Result};
use image::{imageops, imageops::FilterType, DynamicImage, RgbImage};
use ndarray::Array4;
use ort::session::Session;
use ort::value::TensorRef;

use crate::ai::{compute_iou, get_ort_env};
use crate::config::AppConfig;

const YUNET_INPUT_SIZE: usize = 640;
const SFACE_INPUT_SIZE: usize = 112;

/// Canonical ArcFace / SFace 5-point reference landmarks on a 112x112 aligned crop.
const ARCFACE_DST: [(f32, f32); 5] = [
    (38.2946, 51.6963), // right eye (viewer's left)
    (73.5318, 51.5014), // left eye (viewer's right)
    (56.0252, 71.7366), // nose tip
    (41.5493, 92.3655), // right mouth corner
    (70.7299, 92.2041), // left mouth corner
];

#[derive(Debug, Clone)]
pub struct DetectedFace {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub embedding: Vec<f32>,
}

struct RawCandidate {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    score: f32,
    landmarks: [(f32, f32); 5],
}

pub struct FaceEngine {
    yunet: Session,
    sface: Session,
}

impl FaceEngine {
    pub fn load(config: &AppConfig) -> Result<Self> {
        let yunet_path = config
            .resolve_model_path("face_detection_yunet_2023mar.onnx")
            .ok_or_else(|| anyhow!("Missing face_detection_yunet_2023mar.onnx"))?;
        let sface_path = config
            .resolve_model_path("face_recognition_sface_2021dec.onnx")
            .ok_or_else(|| anyhow!("Missing face_recognition_sface_2021dec.onnx"))?;

        let env = get_ort_env()?;
        let yunet = Session::builder(&env)?
            .commit_from_file(&yunet_path)
            .with_context(|| format!("Failed to load YuNet model from {:?}", yunet_path))?;
        let sface = Session::builder(&env)?
            .commit_from_file(&sface_path)
            .with_context(|| format!("Failed to load SFace model from {:?}", sface_path))?;

        Ok(Self { yunet, sface })
    }

    pub fn detect_and_embed(
        &mut self,
        img: &DynamicImage,
        min_confidence: f32,
    ) -> Result<Vec<DetectedFace>> {
        let orig_w = img.width();
        let orig_h = img.height();
        if orig_w == 0 || orig_h == 0 {
            return Ok(Vec::new());
        }

        let rgb = img.to_rgb8();
        let scale = (YUNET_INPUT_SIZE as f32 / orig_w as f32)
            .min(YUNET_INPUT_SIZE as f32 / orig_h as f32);
        let nw = ((orig_w as f32 * scale).round() as u32).clamp(1, YUNET_INPUT_SIZE as u32);
        let nh = ((orig_h as f32 * scale).round() as u32).clamp(1, YUNET_INPUT_SIZE as u32);

        let resized = imageops::resize(&rgb, nw, nh, FilterType::Triangle);
        let scale_x = nw as f32 / orig_w as f32;
        let scale_y = nh as f32 / orig_h as f32;

        // YuNet expects [1, 3, 640, 640] f32 BGR in range 0..255 with top-left placement
        let mut input = Array4::<f32>::zeros((1, 3, YUNET_INPUT_SIZE, YUNET_INPUT_SIZE));
        for y in 0..nh as usize {
            for x in 0..nw as usize {
                let p = resized.get_pixel(x as u32, y as u32);
                input[[0, 0, y, x]] = p[2] as f32; // B
                input[[0, 1, y, x]] = p[1] as f32; // G
                input[[0, 2, y, x]] = p[0] as f32; // R
            }
        }

        let candidates = {
            let outputs = self.yunet.run(ort::inputs![
                "input" => TensorRef::from_array_view(&input)?
            ])?;

            let mut list: Vec<RawCandidate> = Vec::new();
            for stride in [8usize, 16, 32] {
                let cols = YUNET_INPUT_SIZE / stride;
                let stride_f = stride as f32;

                let cls_name = format!("cls_{}", stride);
                let obj_name = format!("obj_{}", stride);
                let bbox_name = format!("bbox_{}", stride);
                let kps_name = format!("kps_{}", stride);

                let cls = outputs[cls_name.as_str()].try_extract_array::<f32>()?;
                let obj = outputs[obj_name.as_str()].try_extract_array::<f32>()?;
                let bbox = outputs[bbox_name.as_str()].try_extract_array::<f32>()?;
                let kps = outputs[kps_name.as_str()].try_extract_array::<f32>()?;

                let num_anchors = cols * cols;
                for k in 0..num_anchors {
                    let c_score = cls[[0, k, 0]].clamp(0.0, 1.0);
                    let o_score = obj[[0, k, 0]].clamp(0.0, 1.0);
                    let score = (c_score * o_score).sqrt();
                    if score < min_confidence {
                        continue;
                    }

                    let row = (k / cols) as f32;
                    let col = (k % cols) as f32;

                    let cx = (col + bbox[[0, k, 0]]) * stride_f / scale_x;
                    let cy = (row + bbox[[0, k, 1]]) * stride_f / scale_y;
                    let fw = bbox[[0, k, 2]].exp() * stride_f / scale_x;
                    let fh = bbox[[0, k, 3]].exp() * stride_f / scale_y;

                    let x1 = ((cx - fw * 0.5).round() as i64).clamp(0, orig_w as i64 - 1);
                    let y1 = ((cy - fh * 0.5).round() as i64).clamp(0, orig_h as i64 - 1);
                    let x2 = ((cx + fw * 0.5).round() as i64).clamp(0, orig_w as i64);
                    let y2 = ((cy + fh * 0.5).round() as i64).clamp(0, orig_h as i64);
                    let w = x2 - x1;
                    let h = y2 - y1;
                    if w < 10 || h < 10 {
                        continue;
                    }

                    let mut landmarks = [(0.0f32, 0.0f32); 5];
                    for (j, slot) in landmarks.iter_mut().enumerate() {
                        let lx = (col + kps[[0, k, j * 2]]) * stride_f / scale_x;
                        let ly = (row + kps[[0, k, j * 2 + 1]]) * stride_f / scale_y;
                        *slot = (lx, ly);
                    }

                    list.push(RawCandidate {
                        x: x1,
                        y: y1,
                        w,
                        h,
                        score,
                        landmarks,
                    });
                }
            }
            list
        };

        if candidates.is_empty() {
            return Ok(Vec::new());
        }

        // NMS matching IoU > 0.35 (highest confidence first, cap at 50 faces per image)
        let mut sorted = candidates;
        sorted.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let mut kept: Vec<RawCandidate> = Vec::new();
        for cand in sorted {
            let box_c = (cand.x, cand.y, cand.w, cand.h);
            if kept
                .iter()
                .any(|k| compute_iou((k.x, k.y, k.w, k.h), box_c) > 0.35)
            {
                continue;
            }
            kept.push(cand);
            if kept.len() >= 50 {
                break;
            }
        }

        let mut results = Vec::with_capacity(kept.len());
        for cand in kept {
            let aligned = align_face_112(&rgb, &cand.landmarks, (cand.x, cand.y, cand.w, cand.h));
            let sface_out = self.sface.run(ort::inputs![
                "data" => TensorRef::from_array_view(&aligned)?
            ])?;
            let emb_arr = sface_out["fc1"].try_extract_array::<f32>()?;
            let mut emb: Vec<f32> = emb_arr.iter().copied().collect();
            l2_normalize(&mut emb);

            results.push(DetectedFace {
                x: cand.x,
                y: cand.y,
                w: cand.w,
                h: cand.h,
                embedding: emb,
            });
        }

        Ok(results)
    }
}

fn l2_normalize(vec: &mut [f32]) {
    let norm = vec.iter().map(|&v| v * v).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for v in vec.iter_mut() {
            *v /= norm;
        }
    }
}

/// Aligns a face crop onto a 112x112 BGR [1, 3, 112, 112] NCHW tensor using a closed-form
/// 5-point similarity transform matching OpenCV FaceRecognizerSF::alignCrop.
fn align_face_112(
    rgb: &RgbImage,
    src_pts: &[(f32, f32); 5],
    fallback_box: (i64, i64, i64, i64),
) -> Array4<f32> {
    let mut sx_mean = 0.0f32;
    let mut sy_mean = 0.0f32;
    let mut dx_mean = 0.0f32;
    let mut dy_mean = 0.0f32;

    for i in 0..5 {
        sx_mean += src_pts[i].0;
        sy_mean += src_pts[i].1;
        dx_mean += ARCFACE_DST[i].0;
        dy_mean += ARCFACE_DST[i].1;
    }
    sx_mean /= 5.0;
    sy_mean /= 5.0;
    dx_mean /= 5.0;
    dy_mean /= 5.0;

    let mut denom = 0.0f32;
    let mut num_a = 0.0f32;
    let mut num_b = 0.0f32;
    for i in 0..5 {
        let px = src_pts[i].0 - sx_mean;
        let py = src_pts[i].1 - sy_mean;
        let qx = ARCFACE_DST[i].0 - dx_mean;
        let qy = ARCFACE_DST[i].1 - dy_mean;
        denom += px * px + py * py;
        num_a += px * qx + py * qy;
        num_b += px * qy - py * qx;
    }

    let mut out = Array4::<f32>::zeros((1, 3, SFACE_INPUT_SIZE, SFACE_INPUT_SIZE));
    if denom < 1e-6 {
        // Fallback: plain crop & resize if landmarks are degenerate
        let (bx, by, bw, bh) = fallback_box;
        let cw = (bw.max(1) as u32).min(rgb.width().saturating_sub(bx.max(0) as u32));
        let ch = (bh.max(1) as u32).min(rgb.height().saturating_sub(by.max(0) as u32));
        if cw > 0 && ch > 0 {
            let crop = imageops::crop_imm(rgb, bx.max(0) as u32, by.max(0) as u32, cw, ch).to_image();
            let resized = imageops::resize(
                &crop,
                SFACE_INPUT_SIZE as u32,
                SFACE_INPUT_SIZE as u32,
                FilterType::Triangle,
            );
            for y in 0..SFACE_INPUT_SIZE {
                for x in 0..SFACE_INPUT_SIZE {
                    let p = resized.get_pixel(x as u32, y as u32);
                    out[[0, 0, y, x]] = p[2] as f32;
                    out[[0, 1, y, x]] = p[1] as f32;
                    out[[0, 2, y, x]] = p[0] as f32;
                }
            }
        }
        return out;
    }

    let a = num_a / denom;
    let b = num_b / denom;
    let det = a * a + b * b;
    if det < 1e-8 {
        return out;
    }

    let tx = dx_mean - (a * sx_mean - b * sy_mean);
    let ty = dy_mean - (b * sx_mean + a * sy_mean);

    let max_x = rgb.width() as i32 - 1;
    let max_y = rgb.height() as i32 - 1;

    for v in 0..SFACE_INPUT_SIZE {
        let dv = v as f32 - ty;
        for u in 0..SFACE_INPUT_SIZE {
            let du = u as f32 - tx;
            let src_x = (a * du + b * dv) / det;
            let src_y = (-b * du + a * dv) / det;

            if src_x < -0.5 || src_y < -0.5 || src_x > rgb.width() as f32 - 0.5 || src_y > rgb.height() as f32 - 0.5 {
                continue;
            }

            let x0 = (src_x.floor() as i32).clamp(0, max_x);
            let y0 = (src_y.floor() as i32).clamp(0, max_y);
            let x1 = (x0 + 1).clamp(0, max_x);
            let y1 = (y0 + 1).clamp(0, max_y);
            let wx = (src_x - x0 as f32).clamp(0.0, 1.0);
            let wy = (src_y - y0 as f32).clamp(0.0, 1.0);

            let p00 = rgb.get_pixel(x0 as u32, y0 as u32).0;
            let p10 = rgb.get_pixel(x1 as u32, y0 as u32).0;
            let p01 = rgb.get_pixel(x0 as u32, y1 as u32).0;
            let p11 = rgb.get_pixel(x1 as u32, y1 as u32).0;

            let w00 = (1.0 - wx) * (1.0 - wy);
            let w10 = wx * (1.0 - wy);
            let w01 = (1.0 - wx) * wy;
            let w11 = wx * wy;

            let r = p00[0] as f32 * w00 + p10[0] as f32 * w10 + p01[0] as f32 * w01 + p11[0] as f32 * w11;
            let g = p00[1] as f32 * w00 + p10[1] as f32 * w10 + p01[1] as f32 * w01 + p11[1] as f32 * w11;
            let bl = p00[2] as f32 * w00 + p10[2] as f32 * w10 + p01[2] as f32 * w01 + p11[2] as f32 * w11;

            out[[0, 0, v, u]] = bl;
            out[[0, 1, v, u]] = g;
            out[[0, 2, v, u]] = r;
        }
    }

    out
}
