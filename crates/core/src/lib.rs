//! Geometry and planning for engraving turned objects on a rotary.
//!
//! Units are millimetres and radians. `z` runs along the axis from the head,
//! `theta` runs around it. This crate has no way to reach the laser.

pub mod art;
pub mod check;
pub mod flat;
pub mod mesh;
pub mod plan;
pub mod preview;
pub mod profile;
pub mod scan;
pub mod sim;
pub mod wrap;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
