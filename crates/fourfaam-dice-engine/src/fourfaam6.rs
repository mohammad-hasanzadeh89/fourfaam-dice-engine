//! Bundled, declarative 4Faam6 rules profile.
//!
//! This module contains the standard `4faam6@1` FDN profile only. It delegates
//! all rule calculation to the generic typed FDN profile IR and never samples
//! dice. A [`StandardProfile`] owns one validated definition, including its
//! parsed `4d6` expression, so callers can reuse it for preflight and manual
//! evaluation without parsing on each resolution.

pub mod standard;

pub use standard::{StandardOutput, StandardProfile, standard_profile};
