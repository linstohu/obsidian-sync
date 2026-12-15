//! Whether a device may reset its vault. See `docs/04-sync-plane.md` §4.6.
//!
//! LiveSync's "overwrite the server with this device" deletes the remote
//! database before uploading. A device may only do that while the vault
//! holds no data, so that a device with an empty or incomplete folder can
//! never wipe notes that other devices synced. Resetting a vault that holds
//! data is an administrator's decision.

use serde::Deserialize;

/// Regular (non-`_local`) documents LiveSync may write before any note or
/// chunk. Checkpoints, the milestone and sync parameters live in `_local`
/// and do not show up in `_all_docs`.
pub const LIVESYNC_SYSTEM_DOCS: &[&str] = &["obsydian_livesync_version", "syncinfo"];

/// Rows to request from `_all_docs`: one more than the system documents,
/// enough to tell whether anything else exists.
pub const PROBE_LIMIT: usize = LIVESYNC_SYSTEM_DOCS.len() + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unexpected _all_docs response")]
pub struct MalformedProbe;

#[derive(Deserialize)]
struct AllDocs {
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    id: String,
}

/// Decides from an `_all_docs?limit=PROBE_LIMIT` response body whether the
/// vault holds no data. Deleted documents are not listed by `_all_docs`.
pub fn holds_no_data(all_docs: &[u8]) -> Result<bool, MalformedProbe> {
    let parsed: AllDocs = serde_json::from_slice(all_docs).map_err(|_| MalformedProbe)?;
    Ok(parsed
        .rows
        .iter()
        .all(|row| LIVESYNC_SYSTEM_DOCS.contains(&row.id.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(ids: &[&str]) -> Vec<u8> {
        let rows: Vec<_> = ids
            .iter()
            .map(|id| serde_json::json!({ "id": id, "key": id, "value": { "rev": "1-a" } }))
            .collect();
        serde_json::to_vec(
            &serde_json::json!({ "total_rows": ids.len(), "offset": 0, "rows": rows }),
        )
        .unwrap()
    }

    #[test]
    fn empty_and_system_only_vaults_hold_no_data() {
        assert_eq!(holds_no_data(&rows(&[])), Ok(true));
        assert_eq!(holds_no_data(&rows(&["syncinfo"])), Ok(true));
        assert_eq!(
            holds_no_data(&rows(&["obsydian_livesync_version", "syncinfo"])),
            Ok(true)
        );
    }

    #[test]
    fn notes_chunks_or_anything_else_count_as_data() {
        assert_eq!(holds_no_data(&rows(&["h:abc"])), Ok(false));
        assert_eq!(holds_no_data(&rows(&["notes/today.md"])), Ok(false));
        assert_eq!(
            holds_no_data(&rows(&["obsydian_livesync_version", "syncinfo", "f:1"])),
            Ok(false)
        );
        assert_eq!(holds_no_data(&rows(&["_design/chunks"])), Ok(false));
    }

    #[test]
    fn malformed_responses_are_rejected() {
        assert_eq!(holds_no_data(b"{}"), Err(MalformedProbe));
        assert_eq!(holds_no_data(b"not json"), Err(MalformedProbe));
        assert_eq!(
            holds_no_data(br#"{"error":"not_found"}"#),
            Err(MalformedProbe)
        );
    }
}
