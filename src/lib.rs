//! Fellowship Theme Studio core library.
//!
//! Provides deterministic local image-to-palette extraction, coordinated
//! light/dark theme generation with variation presets, lock preservation with
//! conflict reporting, minimal-change contrast fixing, portable
//! `.fellowship-theme` export/import, and the testable Studio editor state
//! machine.

pub mod bundle;
pub mod extract;
pub mod oklch;
pub mod palette;
pub mod state;

use std::fmt;

pub use bundle::{
    BUNDLE_EXTENSION, BUNDLE_VERSION, BundleManifest, BundlePreview, ExportResources,
    ImportConflict, ImportResolution, MissingResource, export_bundle, inspect_bundle,
    inspect_bundle_with_installed, install_bundle,
};
pub use extract::{
    ExtractedPalette, ExtractedSwatch, extract_from_image, extract_from_path,
    extract_from_rgb_pixels,
};
pub use palette::{
    BaseRole, ColorSlot, ContrastWarning, GENERATOR_VERSION, GenerationOutput, GenerationRequest,
    LockConflict, LockedRole, ModeLocks, PaletteLocks, Variation, check_contrast, fix_contrast,
    generate, parse_manual_palette,
};
pub use state::{
    CliAction, DraftSnapshot, PendingAction, PreviewMode, RollbackSnapshot, SourceTab, StudioState,
    parse_cli_args, resolved_slot,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioError(pub String);

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StudioError {}
