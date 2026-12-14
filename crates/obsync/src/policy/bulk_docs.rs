//! `_bulk_docs` body inspection. See `docs/04-sync-plane.md` §4.4.
//!
//! Only `_id` is read; every other value is skipped without allocating.
//! Duplicate keys are rejected so that obsync and CouchDB can never
//! disagree about which `_id` a document has.

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkDocsDenial {
    /// A document would create or change a design document.
    DesignDocument,
    /// Not a JSON object with a `docs` array of objects.
    Malformed,
}

// Unknown fields are skipped by serde without being materialised; known
// fields are rejected when they appear twice.
#[derive(Deserialize)]
struct Body {
    docs: Vec<Doc>,
}

#[derive(Deserialize)]
struct Doc {
    #[serde(rename = "_id")]
    id: Option<String>,
}

pub fn check(body: &[u8]) -> Result<(), BulkDocsDenial> {
    let body: Body = serde_json::from_slice(body).map_err(|_| BulkDocsDenial::Malformed)?;
    if body
        .docs
        .iter()
        .filter_map(|doc| doc.id.as_deref())
        .any(|id| id.starts_with("_design/"))
    {
        return Err(BulkDocsDenial::DesignDocument);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_documents_pass() {
        let body = br#"{"docs":[{"_id":"h:abc","data":"x","_revisions":{"start":1,"ids":["a"]}},{"_id":"_local/x"},{"data":1}],"new_edits":false}"#;
        assert_eq!(check(body), Ok(()));
    }

    #[test]
    fn design_documents_are_refused() {
        assert_eq!(
            check(br#"{"docs":[{"_id":"a"},{"_id":"_design/chunks","views":{}}]}"#),
            Err(BulkDocsDenial::DesignDocument)
        );
        // Escaped underscore decodes to the same ID CouchDB would see.
        assert_eq!(
            check(br#"{"docs":[{"_id":"_design/x"}]}"#),
            Err(BulkDocsDenial::DesignDocument)
        );
    }

    #[test]
    fn ambiguous_or_malformed_bodies_are_refused() {
        assert_eq!(
            check(br#"{"docs":[{"_id":"a","_id":"_design/x"}]}"#),
            Err(BulkDocsDenial::Malformed)
        );
        assert_eq!(
            check(br#"{"docs":{"_id":"a"}}"#),
            Err(BulkDocsDenial::Malformed)
        );
        assert_eq!(
            check(br#"{"docs":[{"_id":1}]}"#),
            Err(BulkDocsDenial::Malformed)
        );
        assert_eq!(check(br#"[]"#), Err(BulkDocsDenial::Malformed));
        assert_eq!(check(b"not json"), Err(BulkDocsDenial::Malformed));
    }
}
