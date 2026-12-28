//! Conservative three-way comparison for future embedded metadata reconciliation.
//!
//! This is deliberately independent of sidecar stamps. A caller must supply complete,
//! canonical snapshots of the same selected metadata fields for both sides; an unavailable,
//! unsupported or partially decoded source must be represented as `None`, not an empty slice.
//! This module neither reads files nor establishes or persists a baseline.

/// The observed relationship to the last confirmed common state. These states say which side
/// changed since that state, not which edit happened later on a wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddedSyncStatus {
    /// No trustworthy baseline, incomplete input, or changed field-selection/version.
    Unknown,
    InSync,
    ChangedInCatalog,
    ChangedInFile,
    Conflict,
}

/// A previously confirmed common state. `scope` must change whenever the selected fields or
/// canonical encoding changes. Values are canonical bytes, not timestamps or file size.
#[derive(Clone, Copy, Debug)]
pub struct EmbeddedBaseline<'a> {
    pub scope: &'a str,
    pub catalog: &'a [u8],
    pub file: &'a [u8],
}

/// Compare both current snapshots to a baseline known to have been synchronized successfully.
/// The baseline stores each representation separately because equivalent catalog and file
/// encodings need not be identical. Two independent changes always remain a conflict, even if
/// their bytes happen to match; a caller must explicitly reconcile and record a new baseline.
pub fn embedded_sync_status(
    baseline: Option<EmbeddedBaseline<'_>>,
    scope: &str,
    catalog: Option<&[u8]>,
    file: Option<&[u8]>,
) -> EmbeddedSyncStatus {
    let (Some(baseline), Some(catalog), Some(file)) = (baseline, catalog, file) else {
        return EmbeddedSyncStatus::Unknown;
    };
    if scope.is_empty() || baseline.scope != scope {
        return EmbeddedSyncStatus::Unknown;
    }
    match (baseline.catalog != catalog, baseline.file != file) {
        (false, false) => EmbeddedSyncStatus::InSync,
        (true, false) => EmbeddedSyncStatus::ChangedInCatalog,
        (false, true) => EmbeddedSyncStatus::ChangedInFile,
        (true, true) => EmbeddedSyncStatus::Conflict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_each_change_without_comparing_different_encodings() {
        let base = EmbeddedBaseline { scope: "v1:rating", catalog: b"catalog:1", file: b"xmp:1" };
        let status = |catalog, file| embedded_sync_status(Some(base), "v1:rating", Some(catalog), Some(file));
        assert_eq!(status(b"catalog:1", b"xmp:1"), EmbeddedSyncStatus::InSync);
        assert_eq!(status(b"catalog:2", b"xmp:1"), EmbeddedSyncStatus::ChangedInCatalog);
        assert_eq!(status(b"catalog:1", b"xmp:2"), EmbeddedSyncStatus::ChangedInFile);
        assert_eq!(status(b"catalog:2", b"xmp:2"), EmbeddedSyncStatus::Conflict);
        // Equal byte sequences do not make independently changed sides safe to overwrite.
        assert_eq!(status(b"same", b"same"), EmbeddedSyncStatus::Conflict);
    }

    #[test]
    fn missing_data_or_incompatible_scope_cannot_look_synced() {
        let base = EmbeddedBaseline { scope: "v1:rating", catalog: b"a", file: b"b" };
        assert_eq!(embedded_sync_status(None, "v1:rating", Some(b"a"), Some(b"b")), EmbeddedSyncStatus::Unknown);
        assert_eq!(embedded_sync_status(Some(base), "v1:rating", None, Some(b"b")), EmbeddedSyncStatus::Unknown);
        assert_eq!(embedded_sync_status(Some(base), "v1:rating", Some(b"a"), None), EmbeddedSyncStatus::Unknown);
        assert_eq!(embedded_sync_status(Some(base), "v2:rating", Some(b"a"), Some(b"b")), EmbeddedSyncStatus::Unknown);
        assert_eq!(embedded_sync_status(Some(base), "", Some(b"a"), Some(b"b")), EmbeddedSyncStatus::Unknown);
        // An explicitly read empty snapshot is different from an unreadable file.
        assert_eq!(embedded_sync_status(Some(base), "v1:rating", Some(b"a"), Some(b"")), EmbeddedSyncStatus::ChangedInFile);
    }
}
