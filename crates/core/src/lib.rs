//! Geometry and planning for engraving turned objects on a rotary.
//!
//! Units are millimetres and radians. `z` runs along the axis from the head,
//! `theta` runs around it. This crate has no way to reach the laser.

pub mod art;
pub mod burn;
pub mod casing;
pub mod check;
pub mod contour;
pub mod flat;
pub mod mesh;
pub mod overlay;
pub mod plan;
pub mod preview;
pub mod profile;
pub mod rotary;
pub mod scan;
pub mod silver;
pub mod sim;
pub mod wrap;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
