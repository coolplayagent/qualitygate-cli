//! Builds actionable repair feedback from check reports.

pub mod feedback_projection;
pub mod feedback_rendering;
pub mod feedback_verification;

pub use crate::delivery_export::{delivery_contracts, verified_delivery};
