//! Fellowship Theme Studio core library.
//!
//! Phase 2 provides deterministic local image-to-palette extraction,
//! coordinated light/dark theme generation with variation presets, lock
//! preservation with conflict reporting, and minimal-change contrast fixing.

pub mod extract;
pub mod oklch;
pub mod palette;

use std::fmt;

pub use extract::{ExtractedPalette, ExtractedSwatch, extract_from_image, extract_from_path, extract_from_rgb_pixels};
pub use palette::{
    BaseRole, ColorSlot, ContrastWarning, GENERATOR_VERSION, GenerationOutput, GenerationRequest,
    LockConflict, LockedRole, ModeLocks, PaletteLocks, Variation, check_contrast, fix_contrast,
    generate, parse_manual_palette,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioError(pub String);

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StudioError {}
