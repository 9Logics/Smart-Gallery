use std::time::Instant;
use anyhow::{anyhow, Context, Result};
use image::{imageops, imageops::FilterType, DynamicImage};
use ndarray::{Array2, Array4};
use ort::session::Session;
use ort::value::TensorRef;

use crate::ai::clip_tokenizer::ClipTokenizer;
use crate::ai::get_ort_env;
use crate::config::AppConfig;

const CLIP_IMAGE_SIZE: u32 = 224;
const CLIP_MEAN: [f32; 3] = [0.48145466, 0.4578275, 0.40821073];
const CLIP_STD: [f32; 3] = [0.26862954, 0.26130258, 0.27577711];

pub const GALLERY_TAGS: [&str; 80] = [
    "airplane", "baby", "beach", "bed", "bicycle", "bird", "boat", "book", "bridge", "building",
    "cake", "camera", "car", "cat", "chair", "child", "city", "cloud", "coffee", "computer",
    "concert", "crowd", "dessert", "document", "dog", "drink", "fish", "flower", "food", "forest",
    "fruit", "furniture", "glasses", "graffiti", "group photo", "horse", "house", "indoor", "lake",
    "landscape", "laptop", "meal", "motorcycle", "mountain", "night", "ocean", "outdoor", "party",
    "performance", "pet", "phone", "placard", "plant", "portrait", "poster", "restaurant", "room",
    "screen", "screenshot", "selfie", "sign", "sky", "snow", "stadium", "stage", "street",
    "summer", "sunglasses", "sunrise", "sunset", "table", "text", "train", "tree", "vegetable",
    "vehicle", "wedding", "wild animal", "window", "winter",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeroCategory {
    Good,
    Bad,
    Person,
}

const HERO_PROMPTS: [(&str, HeroCategory); 23] = [
    ("a scenic landscape", HeroCategory::Good),
    ("a mountain scenery", HeroCategory::Good),
    ("a beautiful sunset", HeroCategory::Good),
    ("a coastal view", HeroCategory::Good),
    ("a forest nature", HeroCategory::Good),
    ("a panoramic vista", HeroCategory::Good),
    ("a city skyline", HeroCategory::Good),
    ("autumn foliage", HeroCategory::Good),
    ("a starry night sky", HeroCategory::Good),
    ("blue ocean waves", HeroCategory::Good),
    ("architecture exterior", HeroCategory::Good),
    ("a flower garden", HeroCategory::Good),
    ("a photo of document text", HeroCategory::Bad),
    ("a blurry photo", HeroCategory::Bad),
    ("a receipt or screenshot", HeroCategory::Bad),
    ("a dark empty room", HeroCategory::Bad),
    ("a messy interior", HeroCategory::Bad),
    ("a closeup object", HeroCategory::Bad),
    ("whiteboard notes", HeroCategory::Bad),
    ("a computer screen", HeroCategory::Bad),
    ("a food plate closeup", HeroCategory::Bad),
    ("a selfie portrait of a person", HeroCategory::Person),
    ("a close up photo of people", HeroCategory::Person),
];

pub struct ClipTextEngine {
    text: Session,
    tokenizer: ClipTokenizer,
    gallery_tag_embeds: Option<Vec<[f32; 512]>>,
    hero_tag_embeds: Option<Vec<[f32; 512]>>,
    pub last_used: Instant,
}

impl ClipTextEngine {
    pub fn load(config: &AppConfig) -> Result<Self> {
        let text_path = config
            .resolve_model_path("clip/text_model_quantized.onnx")
            .ok_or_else(|| anyhow!("Missing clip/text_model_quantized.onnx"))?;
        let tok_path = config
            .resolve_model_path("clip/tokenizer.json")
            .ok_or_else(|| anyhow!("Missing clip/tokenizer.json"))?;

        let env = get_ort_env()?;
        let text = Session::builder(&env)?
            .commit_from_file(&text_path)
            .with_context(|| format!("Failed to load CLIP text model from {:?}", text_path))?;
        let tokenizer = ClipTokenizer::from_file(&tok_path)?;

        Ok(Self {
            text,
            tokenizer,
            gallery_tag_embeds: None,
            hero_tag_embeds: None,
            last_used: Instant::now(),
        })
    }

    pub fn encode_text(&mut self, prompts: &[&str]) -> Result<Vec<[f32; 512]>> {
        self.last_used = Instant::now();
        encode_text_with(&mut self.text, &self.tokenizer, prompts)
    }

    fn ensure_gallery_tags(&mut self) -> Result<&[[f32; 512]]> {
        if self.gallery_tag_embeds.is_none() {
            let prompts: Vec<String> = GALLERY_TAGS
                .iter()
                .map(|tag| format!("a photo of a {}", tag))
                .collect();
            let refs: Vec<&str> = prompts.iter().map(|s| s.as_str()).collect();
            let embeds = encode_text_with(&mut self.text, &self.tokenizer, &refs)?;
            self.gallery_tag_embeds = Some(embeds);
        }
        Ok(self.gallery_tag_embeds.as_deref().unwrap())
    }

    fn ensure_hero_tags(&mut self) -> Result<&[[f32; 512]]> {
        if self.hero_tag_embeds.is_none() {
            let refs: Vec<&str> = HERO_PROMPTS.iter().map(|(p, _)| *p).collect();
            let embeds = encode_text_with(&mut self.text, &self.tokenizer, &refs)?;
            self.hero_tag_embeds = Some(embeds);
        }
        Ok(self.hero_tag_embeds.as_deref().unwrap())
    }

    pub fn classify_tags(&mut self, emb: &[f32; 512]) -> Result<String> {
        self.last_used = Instant::now();
        let bank = self.ensure_gallery_tags()?;
        let probs = softmax_similarities(emb, bank, 100.0);
        let mut ranked: Vec<(usize, f32)> = probs.into_iter().enumerate().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let top: Vec<&str> = ranked
            .into_iter()
            .take(5)
            .filter(|(_, p)| *p > 0.03)
            .map(|(idx, _)| GALLERY_TAGS[idx])
            .collect();
        Ok(top.join(","))
    }

    pub fn is_scenic_hero(&mut self, emb: &[f32; 512]) -> Result<bool> {
        self.last_used = Instant::now();
        let bank = self.ensure_hero_tags()?;
        let probs = softmax_similarities(emb, bank, 100.0);

        let mut person_prob = 0.0f32;
        let mut good_prob = 0.0f32;
        let mut bad_prob = 0.0f32;
        let mut best_idx = 0usize;
        let mut best_prob = -1.0f32;

        for (i, &p) in probs.iter().enumerate() {
            if p > best_prob {
                best_prob = p;
                best_idx = i;
            }
            match HERO_PROMPTS[i].1 {
                HeroCategory::Person => person_prob += p,
                HeroCategory::Good => good_prob += p,
                HeroCategory::Bad => bad_prob += p,
            }
        }

        if person_prob > 0.05 {
            return Ok(false);
        }
        Ok(HERO_PROMPTS[best_idx].1 == HeroCategory::Good && good_prob > bad_prob && best_prob > 0.05)
    }
}

pub struct ClipVisionEngine {
    vision: Session,
    pub last_used: Instant,
}

impl ClipVisionEngine {
    pub fn load(config: &AppConfig) -> Result<Self> {
        let vision_path = config
            .resolve_model_path("clip/vision_model_quantized.onnx")
            .ok_or_else(|| anyhow!("Missing clip/vision_model_quantized.onnx"))?;

        let env = get_ort_env()?;
        let vision = Session::builder(&env)?
            .commit_from_file(&vision_path)
            .with_context(|| format!("Failed to load CLIP vision model from {:?}", vision_path))?;

        Ok(Self {
            vision,
            last_used: Instant::now(),
        })
    }

    pub fn encode_images(&mut self, images: &[DynamicImage]) -> Result<Vec<[f32; 512]>> {
        self.last_used = Instant::now();
        if images.is_empty() {
            return Ok(Vec::new());
        }

        let batch = images.len();
        let sz = CLIP_IMAGE_SIZE as usize;
        let mut input = Array4::<f32>::zeros((batch, 3, sz, sz));

        for (b, img) in images.iter().enumerate() {
            let (w, h) = (img.width() as f32, img.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let scale = (CLIP_IMAGE_SIZE as f32) / w.min(h);
            let nw = (w * scale).round().max(CLIP_IMAGE_SIZE as f32) as u32;
            let nh = (h * scale).round().max(CLIP_IMAGE_SIZE as f32) as u32;

            let rgb = img.to_rgb8();
            let resized = imageops::resize(&rgb, nw, nh, FilterType::CatmullRom);
            let x0 = (nw.saturating_sub(CLIP_IMAGE_SIZE)) / 2;
            let y0 = (nh.saturating_sub(CLIP_IMAGE_SIZE)) / 2;

            for y in 0..sz {
                for x in 0..sz {
                    let p = resized.get_pixel(x0 + x as u32, y0 + y as u32).0;
                    input[[b, 0, y, x]] = (p[0] as f32 / 255.0 - CLIP_MEAN[0]) / CLIP_STD[0];
                    input[[b, 1, y, x]] = (p[1] as f32 / 255.0 - CLIP_MEAN[1]) / CLIP_STD[1];
                    input[[b, 2, y, x]] = (p[2] as f32 / 255.0 - CLIP_MEAN[2]) / CLIP_STD[2];
                }
            }
        }

        let outputs = self.vision.run(ort::inputs![
            "pixel_values" => TensorRef::from_array_view(&input)?
        ])?;
        let embeds = outputs["image_embeds"].try_extract_array::<f32>()?;
        extract_normalized_rows(&embeds, batch)
    }
}

fn encode_text_with(
    text_sess: &mut Session,
    tokenizer: &ClipTokenizer,
    prompts: &[&str],
) -> Result<Vec<[f32; 512]>> {
    if prompts.is_empty() {
        return Ok(Vec::new());
    }
    let (flat_ids, rows, cols) = tokenizer.encode_batch(prompts);
    let arr = Array2::from_shape_vec((rows, cols), flat_ids)?;
    let outputs = text_sess.run(ort::inputs![
        "input_ids" => TensorRef::from_array_view(&arr)?
    ])?;
    let embeds = outputs["text_embeds"].try_extract_array::<f32>()?;
    extract_normalized_rows(&embeds, rows)
}

fn extract_normalized_rows(
    arr: &ndarray::ArrayViewD<'_, f32>,
    rows: usize,
) -> Result<Vec<[f32; 512]>> {
    let mut out = Vec::with_capacity(rows);
    for r in 0..rows {
        let mut vec = [0.0f32; 512];
        let mut norm_sq = 0.0f32;
        for c in 0..512 {
            let v = arr[[r, c]];
            vec[c] = v;
            norm_sq += v * v;
        }
        let norm = norm_sq.sqrt();
        if norm > 1e-12 {
            for v in &mut vec {
                *v /= norm;
            }
        }
        out.push(vec);
    }
    Ok(out)
}

fn softmax_similarities(query: &[f32; 512], bank: &[[f32; 512]], logit_scale: f32) -> Vec<f32> {
    if bank.is_empty() {
        return Vec::new();
    }
    let mut logits = Vec::with_capacity(bank.len());
    let mut max_l = f32::NEG_INFINITY;
    for row in bank {
        let dot: f32 = query.iter().zip(row.iter()).map(|(&a, &b)| a * b).sum();
        let l = dot * logit_scale;
        if l > max_l {
            max_l = l;
        }
        logits.push(l);
    }
    let mut sum = 0.0f32;
    for l in &mut logits {
        let e = (*l - max_l).exp();
        *l = e;
        sum += e;
    }
    if sum > 0.0 {
        for p in &mut logits {
            *p /= sum;
        }
    }
    logits
}
