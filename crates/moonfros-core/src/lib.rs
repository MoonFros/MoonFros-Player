//! MoonFros core.
//!
//! This crate holds everything that is not about *this* machine or *this* UI:
//! storage, models, and (from Phase 1) filename parsing and matching. It has no
//! Tauri, no windowing, no network — so the same logic can serve a macOS, Linux
//! or mobile build later.

pub mod db;
pub mod metadata;
pub mod models;
pub mod parser;

pub use db::{open, migrate, schema_version, DbError, SCHEMA_VERSION};
pub use metadata::{best_match, normalize_title, title_score, MetadataCandidate, MetadataProvider, MetadataQuery};
pub use models::MediaKind;
pub use parser::{parse_name, parse_path, ParsedMedia};
