//! Perceptual colour math in OKLab / OKLCH (Björn Ottosson's formulation).
//!
//! Used by both image extraction (clustering in OKLab) and coordinated light /
//! dark palette synthesis (independent lightness & chroma with shared hue and
//! gamut-safe sRGB mapping).

use fellowship_theme::Rgb;

/// A colour in OKLab (`l` in 0..=1, `a`/`b` chromatic axes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

/// A colour in OKLCH (`l` in 0..=1, `c` >= 0, `h` in radians `-pi..=pi`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

fn srgb_to_linear(u: u8) -> f64 {
    let x = u as f64 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_f64(x: f64) -> f64 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

impl Oklab {
    pub fn from_rgb(rgb: Rgb) -> Self {
        let r = srgb_to_linear(rgb.0);
        let g = srgb_to_linear(rgb.1);
        let b = srgb_to_linear(rgb.2);

        let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
        let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
        let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

        let l_ = l.cbrt();
        let m_ = m.cbrt();
        let s_ = s.cbrt();

        Self {
            l: 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
            a: 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
            b: 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
        }
    }

    /// Convert OKLab to linear RGB without clamping (used for gamut checks).
    fn to_linear_rgb(self) -> (f64, f64, f64) {
        let l_ = self.l + 0.3963377774 * self.a + 0.2158037573 * self.b;
        let m_ = self.l - 0.1055613458 * self.a - 0.0638541728 * self.b;
        let s_ = self.l - 0.0894841775 * self.a - 1.2914855480 * self.b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
        let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
        let b = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
        (r, g, b)
    }

    pub fn to_oklch(self) -> Oklch {
        let c = (self.a * self.a + self.b * self.b).sqrt();
        let h = self.b.atan2(self.a);
        Oklch { l: self.l, c, h }
    }

    /// Squared Euclidean distance in OKLab (perceptual distance squared).
    pub fn dist_sq(self, other: Self) -> f64 {
        let dl = self.l - other.l;
        let da = self.a - other.a;
        let db = self.b - other.b;
        dl * dl + da * da + db * db
    }

    pub fn dist(self, other: Self) -> f64 {
        self.dist_sq(other).sqrt()
    }

    /// Gamut-safe conversion to 8-bit sRGB (reduces chroma along constant L and
    /// hue when outside sRGB gamut).
    pub fn to_rgb_gamut(self) -> Rgb {
        self.to_oklch().to_rgb_gamut()
    }
}

impl Oklch {
    pub fn from_rgb(rgb: Rgb) -> Self {
        Oklab::from_rgb(rgb).to_oklch()
    }

    pub fn to_oklab(self) -> Oklab {
        Oklab {
            l: self.l,
            a: self.c * self.h.cos(),
            b: self.c * self.h.sin(),
        }
    }

    /// Convert to sRGB while preserving perceptual lightness `l` and hue `h` by
    /// reducing chroma `c` if out of sRGB gamut.
    pub fn to_rgb_gamut(self) -> Rgb {
        let l = self.l.clamp(0.0, 1.0);
        if l <= 0.0 {
            return Rgb(0, 0, 0);
        }
        if l >= 1.0 {
            return Rgb(255, 255, 255);
        }
        let target_c = self.c.max(0.0);
        let in_gamut = |c: f64| {
            let (r, g, b) = (Oklch { l, c, h: self.h }).to_oklab().to_linear_rgb();
            const EPS: f64 = 1e-6;
            let range = -EPS..=1.0 + EPS;
            range.contains(&r) && range.contains(&g) && range.contains(&b)
        };

        let c = if in_gamut(target_c) {
            target_c
        } else {
            let mut lo = 0.0;
            let mut hi = target_c;
            for _ in 0..24 {
                let mid = 0.5 * (lo + hi);
                if in_gamut(mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            lo
        };

        let (r, g, b) = (Oklch { l, c, h: self.h }).to_oklab().to_linear_rgb();
        let to_u8 = |lin: f64| {
            let s = linear_to_srgb_f64(lin.clamp(0.0, 1.0));
            (s * 255.0).round().clamp(0.0, 255.0) as u8
        };
        Rgb(to_u8(r), to_u8(g), to_u8(b))
    }

    /// Hue angle in degrees `0.0..360.0`.
    pub fn hue_degrees(self) -> f64 {
        let d = self.h.to_degrees();
        if d < 0.0 { d + 360.0 } else { d }
    }
}

/// Shortest angular distance between two hues in radians (`0..=pi`).
pub fn hue_distance(h1: f64, h2: f64) -> f64 {
    let mut d = (h1 - h2).abs() % std::f64::consts::TAU;
    if d > std::f64::consts::PI {
        d = std::f64::consts::TAU - d;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_srgb_through_oklch() {
        for rgb in [
            Rgb(0, 0, 0),
            Rgb(255, 255, 255),
            Rgb(0x10, 0x1A, 0x17),
            Rgb(0xC5, 0xA4, 0x65),
            Rgb(0x9A, 0xC8, 0xE7),
            Rgb(0x8E, 0x49, 0x2C),
            Rgb(255, 0, 0),
            Rgb(0, 255, 0),
            Rgb(0, 0, 255),
        ] {
            let back = Oklch::from_rgb(rgb).to_rgb_gamut();
            assert!(
                (rgb.0 as i16 - back.0 as i16).abs() <= 1
                    && (rgb.1 as i16 - back.1 as i16).abs() <= 1
                    && (rgb.2 as i16 - back.2 as i16).abs() <= 1,
                "round-trip drift for {rgb:?} -> {back:?}"
            );
        }
    }
}
