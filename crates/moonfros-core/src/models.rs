//! Small shared model types. Kept deliberately thin in Phase 0 — the parser and
//! matcher in Phase 1 add the richer types.

/// What a file in the library actually is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Movie,
    Episode,
    Extra,
    Unknown,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Movie => "movie",
            MediaKind::Episode => "episode",
            MediaKind::Extra => "extra",
            MediaKind::Unknown => "unknown",
        }
    }

    pub fn from_str(value: &str) -> Self {
        match value {
            "movie" => MediaKind::Movie,
            "episode" => MediaKind::Episode,
            "extra" => MediaKind::Extra,
            _ => MediaKind::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_kind_round_trips_through_its_stored_string() {
        for kind in [
            MediaKind::Movie,
            MediaKind::Episode,
            MediaKind::Extra,
            MediaKind::Unknown,
        ] {
            assert_eq!(MediaKind::from_str(kind.as_str()), kind);
        }
        assert_eq!(MediaKind::from_str("nonsense"), MediaKind::Unknown);
    }
}
