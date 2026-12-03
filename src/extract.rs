//! Deterministic local image-to-palette colour extraction.
//!
//! Samples pixels on a deterministic grid, clusters them in OKLab with fixed
//! farthest-point initialization (no randomness), merges near-duplicates, and
//! ranks representative swatches for accent selection and atmosphere tinting.

use std::path::Path;

use fellowship_theme::Rgb;
use image::DynamicImage;

use crate::StudioError;
use crate::oklch::{Oklab, Oklch};

/// Maximum samples taken from an image along each axis (at most 128 × 128).
const MAX_GRID: u32 = 128;
/// Initial cluster count before merging near-identical swatches.
const INITIAL_CLUSTERS: usize = 10;
/// Maximum swatches surfaced to the user in the picker.
const MAX_SWATCHES: usize = 8;
/// OKLab distance threshold below which two clusters are merged.
const MERGE_DISTANCE: f64 = 0.055;
/// Below this maximum chroma across all swatches, the input is monochrome.
const MONOCHROME_CHROMA: f64 = 0.025;

/// One representative colour extracted from an image or pixel buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtractedSwatch {
    pub rgb: Rgb,
    /// Fraction of sampled opaque pixels represented by this swatch (`0.0..=1.0`).
    pub share: f32,
    /// OKLCH lightness (`0.0..=1.0`).
    pub lightness: f32,
    /// OKLCH chroma (`>= 0.0`).
    pub chroma: f32,
    /// OKLCH hue in degrees (`0.0..360.0`).
    pub hue_degrees: f32,
}

/// Complete extraction result used to seed Theme Studio's palette picker and generator.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedPalette {
    /// Representative swatches ordered with the strongest accent candidates and
    /// distinct atmospheric colours first.
    pub swatches: Vec<ExtractedSwatch>,
    /// Best default accent choice from the image.
    pub suggested_accent: Rgb,
    /// Dominant atmospheric colour used to tint backgrounds and surfaces.
    pub atmosphere: Rgb,
    /// True when the image is effectively greyscale / monochrome.
    pub is_monochrome: bool,
}

impl ExtractedPalette {
    /// Source colours suitable for passing directly into [`crate::GenerationRequest`].
    pub fn source_colors(&self) -> Vec<Rgb> {
        self.swatches.iter().map(|s| s.rgb).collect()
    }
}

/// Load a PNG, JPEG, or WebP image from `path` and extract representative colours locally.
pub fn extract_from_path(path: &Path) -> Result<ExtractedPalette, StudioError> {
    let img = image::open(path)
        .map_err(|e| StudioError(format!("could not read image {}: {e}", path.display())))?;
    Ok(extract_from_image(&img))
}

/// Extract representative colours from an already-decoded [`DynamicImage`].
pub fn extract_from_image(img: &DynamicImage) -> ExtractedPalette {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return fallback_palette();
    }

    let step_x = (w / MAX_GRID).max(1);
    let step_y = (h / MAX_GRID).max(1);
    let mut pixels = Vec::with_capacity(((w / step_x + 1) * (h / step_y + 1)) as usize);

    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let p = rgba.get_pixel(x, y);
            if p[3] >= 128 {
                pixels.push(Rgb(p[0], p[1], p[2]));
            }
            x += step_x;
        }
        y += step_y;
    }

    if pixels.is_empty() {
        // Every sampled pixel was transparent; fall back to RGB ignoring alpha.
        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let p = rgba.get_pixel(x, y);
                pixels.push(Rgb(p[0], p[1], p[2]));
                x += step_x;
            }
            y += step_y;
        }
    }

    extract_from_rgb_pixels(&pixels)
}

/// Extract representative colours deterministically from a slice of [`Rgb`] pixels.
pub fn extract_from_rgb_pixels(pixels: &[Rgb]) -> ExtractedPalette {
    if pixels.is_empty() {
        return fallback_palette();
    }

    // Subsample deterministically if caller passed a very large buffer directly.
    let stride = (pixels.len() / (MAX_GRID as usize * MAX_GRID as usize)).max(1);
    let samples: Vec<Oklab> = pixels
        .iter()
        .step_by(stride)
        .map(|&rgb| Oklab::from_rgb(rgb))
        .collect();

    let total = samples.len() as f64;
    let k = INITIAL_CLUSTERS.min(samples.len());

    // Deterministic farthest-point seeding in OKLab:
    // 1. Seed 0 = sample closest to the mean colour (stable anchor).
    let mean = mean_oklab(&samples);
    let first_idx = samples
        .iter()
        .enumerate()
        .min_by(|(ia, a), (ib, b)| {
            a.dist_sq(mean)
                .total_cmp(&b.dist_sq(mean))
                .then_with(|| ia.cmp(ib))
        })
        .map(|(i, _)| i)
        .unwrap_or(0);

    let mut centroids = Vec::with_capacity(k);
    centroids.push(samples[first_idx]);
    let mut min_dist_sq: Vec<f64> = samples.iter().map(|s| s.dist_sq(centroids[0])).collect();

    while centroids.len() < k {
        let mut best_idx = None;
        let mut best_d = 0.0;
        for (i, &d) in min_dist_sq.iter().enumerate() {
            if d > best_d {
                best_d = d;
                best_idx = Some(i);
            }
        }
        let Some(idx) = best_idx else {
            break;
        };
        if best_d < 1e-7 {
            break;
        }
        let next = samples[idx];
        centroids.push(next);
        for (i, s) in samples.iter().enumerate() {
            let d = s.dist_sq(next);
            if d < min_dist_sq[i] {
                min_dist_sq[i] = d;
            }
        }
    }

    // 12 Lloyd k-means iterations in OKLab.
    let mut assignments = vec![0usize; samples.len()];
    let mut counts = vec![0usize; centroids.len()];
    for _ in 0..12 {
        let mut sums = vec![(0.0f64, 0.0f64, 0.0f64); centroids.len()];
        counts.fill(0);
        let mut changed = false;

        for (i, &s) in samples.iter().enumerate() {
            let mut best_c = 0usize;
            let mut best_d = f64::INFINITY;
            for (ci, &c) in centroids.iter().enumerate() {
                let d = s.dist_sq(c);
                if d < best_d {
                    best_d = d;
                    best_c = ci;
                }
            }
            if assignments[i] != best_c {
                assignments[i] = best_c;
                changed = true;
            }
            sums[best_c].0 += s.l;
            sums[best_c].1 += s.a;
            sums[best_c].2 += s.b;
            counts[best_c] += 1;
        }

        for (ci, c) in centroids.iter_mut().enumerate() {
            if counts[ci] > 0 {
                let n = counts[ci] as f64;
                *c = Oklab { l: sums[ci].0 / n, a: sums[ci].1 / n, b: sums[ci].2 / n };
            }
        }
        if !changed {
            break;
        }
    }

    // Collect non-empty clusters sorted by population descending, then deterministic colour order.
    let mut clusters: Vec<(Oklab, usize)> = centroids
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .collect();
    clusters.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.l.total_cmp(&b.0.l))
            .then_with(|| a.0.a.total_cmp(&b.0.a))
            .then_with(|| a.0.b.total_cmp(&b.0.b))
    });

    // Merge clusters closer than MERGE_DISTANCE (weighted average).
    let mut merged: Vec<(Oklab, usize)> = Vec::new();
    for (lab, count) in clusters {
        if let Some((existing, ex_count)) = merged
            .iter_mut()
            .find(|(m, _)| m.dist(lab) < MERGE_DISTANCE)
        {
            let total_w = (*ex_count + count) as f64;
            let w1 = *ex_count as f64 / total_w;
            let w2 = count as f64 / total_w;
            *existing = Oklab {
                l: existing.l * w1 + lab.l * w2,
                a: existing.a * w1 + lab.a * w2,
                b: existing.b * w1 + lab.b * w2,
            };
            *ex_count += count;
        } else {
            merged.push((lab, count));
        }
    }

    // Re-sort after merging by population descending.
    merged.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.l.total_cmp(&b.0.l))
            .then_with(|| a.0.a.total_cmp(&b.0.a))
    });

    let mut swatches: Vec<ExtractedSwatch> = merged
        .iter()
        .map(|&(lab, count)| {
            let rgb = lab.to_rgb_gamut();
            let lch = Oklch::from_rgb(rgb);
            ExtractedSwatch {
                rgb,
                share: (count as f64 / total) as f32,
                lightness: lch.l as f32,
                chroma: lch.c as f32,
                hue_degrees: lch.hue_degrees() as f32,
            }
        })
        .collect();

    // Deduplicate identical RGB values after 8-bit rounding.
    let mut deduped: Vec<ExtractedSwatch> = Vec::new();
    for s in swatches.drain(..) {
        if let Some(existing) = deduped.iter_mut().find(|d| d.rgb == s.rgb) {
            existing.share += s.share;
        } else {
            deduped.push(s);
        }
    }
    swatches = deduped;

    let max_chroma = swatches.iter().map(|s| s.chroma as f64).fold(0.0, f64::max);
    let is_monochrome = max_chroma < MONOCHROME_CHROMA;

    // Atmosphere: highest-share swatch (falling back to mean).
    let atmosphere = swatches.first().map(|s| s.rgb).unwrap_or_else(|| mean.to_rgb_gamut());

    // Suggested accent: score vibrant, well-balanced swatches with meaningful presence.
    let suggested_accent = swatches
        .iter()
        .max_by(|a, b| {
            accent_score(a, is_monochrome)
                .total_cmp(&accent_score(b, is_monochrome))
                .then_with(|| a.share.total_cmp(&b.share))
                .then_with(|| a.rgb.hex().cmp(&b.rgb.hex()))
        })
        .map(|s| s.rgb)
        .unwrap_or(atmosphere);

    // Order surfaced swatches: suggested accent first, then remaining by visual
    // usefulness (distinct vibrant accents + dominant atmospheric tones), capped at MAX_SWATCHES.
    swatches.sort_by(|a, b| {
        let a_is_suggested = a.rgb == suggested_accent;
        let b_is_suggested = b.rgb == suggested_accent;
        b_is_suggested
            .cmp(&a_is_suggested)
            .then_with(|| {
                let sa = accent_score(a, is_monochrome) * 0.65 + (a.share as f64) * 0.35;
                let sb = accent_score(b, is_monochrome) * 0.65 + (b.share as f64) * 0.35;
                sb.total_cmp(&sa)
            })
            .then_with(|| a.rgb.hex().cmp(&b.rgb.hex()))
    });
    swatches.truncate(MAX_SWATCHES);

    ExtractedPalette {
        swatches,
        suggested_accent,
        atmosphere,
        is_monochrome,
    }
}

fn accent_score(s: &ExtractedSwatch, is_monochrome: bool) -> f64 {
    let l = s.lightness as f64;
    let c = s.chroma as f64;
    let share = (s.share as f64).clamp(0.0, 1.0);

    // Prefer mid-range lightness (0.35..0.80) over pure black/white.
    let lightness_fit = 1.0 - ((l - 0.58).abs() / 0.58).clamp(0.0, 1.0);
    // Give meaningful weight even to smaller vibrant highlights (e.g. a glowing ember or flower).
    let presence = share.sqrt().clamp(0.12, 1.0);

    if is_monochrome {
        lightness_fit * 0.55 + presence * 0.45
    } else {
        // Chroma drives accent identity; very tiny noise specks (< 0.4%) are damped.
        let noise_damp = if share < 0.004 { 0.4 } else { 1.0 };
        let chroma_fit = (c / 0.18).min(1.2);
        (chroma_fit * 0.62 + lightness_fit * 0.23 + presence * 0.15) * noise_damp
    }
}

fn mean_oklab(samples: &[Oklab]) -> Oklab {
    let n = samples.len().max(1) as f64;
    let (mut l, mut a, mut b) = (0.0, 0.0, 0.0);
    for s in samples {
        l += s.l;
        a += s.a;
        b += s.b;
    }
    Oklab { l: l / n, a: a / n, b: b / n }
}

fn fallback_palette() -> ExtractedPalette {
    let rgb = Rgb(0x60, 0x70, 0x78);
    let lch = Oklch::from_rgb(rgb);
    ExtractedPalette {
        swatches: vec![ExtractedSwatch {
            rgb,
            share: 1.0,
            lightness: lch.l as f32,
            chroma: lch.c as f32,
            hue_degrees: lch.hue_degrees() as f32,
        }],
        suggested_accent: rgb,
        atmosphere: rgb,
        is_monochrome: true,
    }
}
