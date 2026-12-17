//! MoonFros core.
//!
//! This crate holds everything that is not about *this* machine or *this* UI:
//! storage, models, filename parsing and matching. It has no
//! Tauri, no windowing, no network — so the same logic can serve a macOS, Linux
//! or mobile build later.

pub mod db;
pub mod details;
pub mod metadata;
pub mod models;
pub mod parser;
pub mod recommend;

pub use db::{open, migrate, schema_version, DbError, SCHEMA_VERSION};
pub use details::TitleDetails;
pub use recommend::{explain, rank, Explanation, RecTitle};
pub use metadata::{best_match, normalize_title, title_score, MetadataCandidate, MetadataProvider, MetadataQuery};
pub use models::MediaKind;
pub use parser::{parse_name, parse_path, ParsedMedia};
