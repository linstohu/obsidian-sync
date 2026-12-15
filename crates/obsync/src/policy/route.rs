//! Database binding and the request-scope allowlist.
//! See `docs/04-sync-plane.md` §3 and §4.
//!
//! The path is split on `/` first and each segment is percent-decoded once,
//! so an encoded `/` inside a document ID stays part of that ID. Requests
//! are forwarded with their original raw path.

use percent_encoding::percent_decode_str;

use crate::domain::device::Access;

/// Upper bound for `timeout` and `heartbeat` on `_changes`, in milliseconds.
pub const MAX_CHANGES_WAIT_MS: u64 = 60_000;
/// Upper bound for `limit` on `_changes`.
pub const MAX_CHANGES_LIMIT: u64 = 100_000;

/// An allowed request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub route: Route,
    /// The `_bulk_docs` body must be inspected before forwarding.
    pub inspect_bulk_docs: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// `GET /`: answered by obsync with a minimal welcome document.
    ServerInfo,
    DbInfo,
    /// `PUT /{db}`: answered by obsync (the database always exists).
    DbCreate,
    /// `DELETE /{db}`: a reset request, carried out by the reconciler.
    DbReset,
    Changes(ChangesFeed),
    AllDocs,
    BulkGet,
    RevsDiff,
    BulkDocs,
    Doc,
    Attachment,
    Local,
}

impl Route {
    /// Stable, non-identifying label for logs, metrics and audit.
    pub fn category(self) -> &'static str {
        match self {
            Self::ServerInfo => "server_info",
            Self::DbInfo => "db_info",
            Self::DbCreate => "db_create",
            Self::DbReset => "db_reset",
            Self::Changes(_) => "changes",
            Self::AllDocs => "all_docs",
            Self::BulkGet => "bulk_get",
            Self::RevsDiff => "revs_diff",
            Self::BulkDocs => "bulk_docs",
            Self::Doc => "doc",
            Self::Attachment => "attachment",
            Self::Local => "local",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    Normal,
    Longpoll,
    Continuous,
}

/// What the forwarder needs to size `_changes` timeouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangesFeed {
    pub feed: Feed,
    pub timeout_ms: Option<u64>,
    pub heartbeat_ms: Option<u64>,
}

/// Why a request is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// `403`: outside the allowlist. `category` labels what was attempted.
    Forbidden(&'static str),
    /// `400`: malformed path or parameters.
    BadRequest(&'static str),
    /// `400`: a query parameter outside the route's allowlist. Carries the
    /// attempted route and the parameter name if it appears in any allowlist
    /// (`"other"` otherwise), so that logs never echo client-chosen names.
    UnsupportedParameter {
        route: &'static str,
        parameter: &'static str,
    },
}

impl Denial {
    pub fn category(self) -> &'static str {
        match self {
            Self::Forbidden(category) => category,
            Self::BadRequest(_) | Self::UnsupportedParameter { .. } => "bad_request",
        }
    }
}

const INVALID_PATH: Denial = Denial::BadRequest("Invalid path.");

const DB_INFO_PARAMS: &[&str] = &[];
const CHANGES_PARAMS: &[&str] = &[
    "att_encoding_info",
    "attachments",
    "conflicts",
    "descending",
    "doc_ids",
    "feed",
    "filter",
    "heartbeat",
    "include_docs",
    "limit",
    // Sent by LiveSync when a device fetches everything from the server
    // ("Reset synchronisation on this device"); CouchDB ignores it.
    "revs",
    "seq_interval",
    "since",
    "style",
    "timeout",
];
const ALL_DOCS_PARAMS: &[&str] = &[
    "att_encoding_info",
    "attachments",
    "conflicts",
    "descending",
    "end_key",
    "end_key_doc_id",
    "endkey",
    "endkey_docid",
    "include_docs",
    "inclusive_end",
    "key",
    "keys",
    "limit",
    "skip",
    "start_key",
    "start_key_doc_id",
    "startkey",
    "startkey_docid",
    "update_seq",
];
const BULK_GET_PARAMS: &[&str] = &["att_encoding_info", "attachments", "latest", "revs"];
const NO_PARAMS: &[&str] = &[];
const DOC_READ_PARAMS: &[&str] = &[
    "att_encoding_info",
    "attachments",
    "atts_since",
    "conflicts",
    "deleted_conflicts",
    "latest",
    "local_seq",
    "meta",
    "open_revs",
    "rev",
    "revs",
    "revs_info",
    "update_seq",
];
const DOC_PUT_PARAMS: &[&str] = &["new_edits", "rev"];
const REV_PARAM: &[&str] = &["rev"];
const ALL_PARAMS: &[&[&str]] = &[
    CHANGES_PARAMS,
    ALL_DOCS_PARAMS,
    BULK_GET_PARAMS,
    DOC_READ_PARAMS,
    DOC_PUT_PARAMS,
];

/// The parameter name as a `'static` allowlisted name, or `"other"`.
fn known_parameter(name: &str) -> &'static str {
    ALL_PARAMS
        .iter()
        .flat_map(|list| list.iter())
        .find(|known| **known == name)
        .copied()
        .unwrap_or("other")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Head,
    Put,
    Post,
    Delete,
    Other,
}

impl Method {
    fn parse(method: &str) -> Self {
        match method {
            "GET" => Self::Get,
            "HEAD" => Self::Head,
            "PUT" => Self::Put,
            "POST" => Self::Post,
            "DELETE" => Self::Delete,
            _ => Self::Other,
        }
    }

    fn is_read(self) -> bool {
        matches!(self, Self::Get | Self::Head)
    }
}

/// Decides whether a device bound to `db` with `access` may make this
/// request. `raw_path` and `raw_query` are as received (still encoded).
pub fn check(
    method: &str,
    raw_path: &str,
    raw_query: Option<&str>,
    db: &str,
    access: Access,
) -> Result<Allowed, Denial> {
    let method = Method::parse(method);
    let segments = decode_segments(raw_path)?;
    let Some((first, rest)) = segments.split_first() else {
        // `/`: PouchDB reads the server UUID from it before replicating.
        return match method {
            Method::Get | Method::Head if raw_query.is_none_or(str::is_empty) => Ok(Allowed {
                route: Route::ServerInfo,
                inspect_bulk_docs: false,
            }),
            _ => Err(Denial::Forbidden("server")),
        };
    };
    // `/`, `/_session`, `/_all_dbs`, `/_node/...`, `/_users`, ...
    if first.is_empty() || first.starts_with('_') {
        return Err(Denial::Forbidden("server"));
    }
    if first != db {
        return Err(Denial::Forbidden("other_db"));
    }
    let params = parse_query(raw_query)?;

    let (route, allowed_params, write) = route(method, rest)?;
    if write && !access.can_write() {
        return Err(Denial::Forbidden("read_only"));
    }
    for (key, _) in &params {
        if !allowed_params.contains(&key.as_str()) {
            return Err(Denial::UnsupportedParameter {
                route: route.category(),
                parameter: known_parameter(key),
            });
        }
    }

    let route = match route {
        Route::Changes(_) => Route::Changes(changes_feed(&params)?),
        other => other,
    };
    Ok(Allowed {
        route,
        inspect_bulk_docs: route == Route::BulkDocs,
    })
}

/// `(route, allowed query parameters, is a write)`.
fn route(
    method: Method,
    rest: &[String],
) -> Result<(Route, &'static [&'static str], bool), Denial> {
    use Method::{Delete, Get, Head, Post, Put};
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let forbidden_method = Denial::Forbidden("method");

    match rest.as_slice() {
        // `/{db}` and `/{db}/`
        [] | [""] => match method {
            Get | Head => Ok((Route::DbInfo, DB_INFO_PARAMS, false)),
            // Never forwarded: obsync answers these itself.
            Put => Ok((Route::DbCreate, NO_PARAMS, true)),
            Delete => Ok((Route::DbReset, NO_PARAMS, true)),
            _ => Err(forbidden_method),
        },
        ["_changes"] => match method {
            Get | Post => Ok((Route::Changes(DEFAULT_FEED), CHANGES_PARAMS, false)),
            _ => Err(forbidden_method),
        },
        ["_all_docs"] => match method {
            Get | Post => Ok((Route::AllDocs, ALL_DOCS_PARAMS, false)),
            _ => Err(forbidden_method),
        },
        ["_bulk_get"] => match method {
            Post => Ok((Route::BulkGet, BULK_GET_PARAMS, false)),
            _ => Err(forbidden_method),
        },
        ["_revs_diff"] => match method {
            Post => Ok((Route::RevsDiff, NO_PARAMS, false)),
            _ => Err(forbidden_method),
        },
        ["_bulk_docs"] => match method {
            Post => Ok((Route::BulkDocs, NO_PARAMS, true)),
            _ => Err(forbidden_method),
        },
        ["_local", id] if !id.is_empty() => match method {
            Get | Head => Ok((Route::Local, NO_PARAMS, false)),
            // Replication checkpoints: needed by read-only devices too.
            Put => Ok((Route::Local, REV_PARAM, false)),
            Delete => Ok((Route::Local, REV_PARAM, true)),
            _ => Err(forbidden_method),
        },
        ["_design", ..] => Err(Denial::Forbidden("design")),
        [special, ..] if special.starts_with('_') => Err(Denial::Forbidden("special")),
        [doc] if !doc.is_empty() => match method {
            Get | Head => Ok((Route::Doc, DOC_READ_PARAMS, false)),
            Put => Ok((Route::Doc, DOC_PUT_PARAMS, true)),
            Delete => Ok((Route::Doc, REV_PARAM, true)),
            _ => Err(forbidden_method),
        },
        [doc, attachment @ ..] if !doc.is_empty() && attachment.iter().all(|s| !s.is_empty()) => {
            match method {
                m if m.is_read() => Ok((Route::Attachment, REV_PARAM, false)),
                Put | Delete => Ok((Route::Attachment, REV_PARAM, true)),
                _ => Err(forbidden_method),
            }
        }
        _ => Err(INVALID_PATH),
    }
}

const DEFAULT_FEED: ChangesFeed = ChangesFeed {
    feed: Feed::Normal,
    timeout_ms: None,
    heartbeat_ms: None,
};

fn changes_feed(params: &[(String, String)]) -> Result<ChangesFeed, Denial> {
    let mut feed = DEFAULT_FEED;
    for (key, value) in params {
        match key.as_str() {
            "feed" => {
                feed.feed = match value.as_str() {
                    "normal" => Feed::Normal,
                    "longpoll" => Feed::Longpoll,
                    "continuous" => Feed::Continuous,
                    _ => return Err(Denial::BadRequest("Unsupported feed.")),
                }
            }
            "timeout" => feed.timeout_ms = Some(wait_ms(value)?),
            "heartbeat" => {
                feed.heartbeat_ms = Some(if value == "true" {
                    MAX_CHANGES_WAIT_MS
                } else {
                    wait_ms(value)?
                });
            }
            "filter" if !matches!(value.as_str(), "_doc_ids" | "_selector") => {
                return Err(Denial::Forbidden("changes_filter"));
            }
            "limit" => {
                let limit: u64 = value
                    .parse()
                    .map_err(|_| Denial::BadRequest("Invalid limit."))?;
                if limit > MAX_CHANGES_LIMIT {
                    return Err(Denial::BadRequest("Limit is too large."));
                }
            }
            _ => {}
        }
    }
    Ok(feed)
}

fn wait_ms(value: &str) -> Result<u64, Denial> {
    let ms: u64 = value
        .parse()
        .map_err(|_| Denial::BadRequest("Invalid timeout or heartbeat."))?;
    if ms > MAX_CHANGES_WAIT_MS {
        return Err(Denial::BadRequest("Timeout or heartbeat is too long."));
    }
    Ok(ms)
}

/// Splits on `/` and percent-decodes each segment once. Rejects `.`, `..`,
/// empty segments (except one trailing), invalid UTF-8 and control
/// characters.
fn decode_segments(raw_path: &str) -> Result<Vec<String>, Denial> {
    let Some(path) = raw_path.strip_prefix('/') else {
        return Err(INVALID_PATH);
    };
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<&str> = path.split('/').collect();
    let last = raw.len() - 1;
    let mut segments = Vec::with_capacity(raw.len());
    for (index, segment) in raw.iter().enumerate() {
        // Only `/{db}/` may end with an empty segment.
        if segment.is_empty() && !(index == last && index == 1) {
            return Err(INVALID_PATH);
        }
        let decoded = percent_decode_str(segment)
            .decode_utf8()
            .map_err(|_| INVALID_PATH)?;
        if decoded == "." || decoded == ".." || decoded.chars().any(char::is_control) {
            return Err(INVALID_PATH);
        }
        // An encoded `/` is fine inside a document ID, never in the database name.
        if index == 0 && decoded.contains('/') {
            return Err(INVALID_PATH);
        }
        segments.push(decoded.into_owned());
    }
    Ok(segments)
}

fn parse_query(raw_query: Option<&str>) -> Result<Vec<(String, String)>, Denial> {
    let Some(query) = raw_query.filter(|q| !q.is_empty()) else {
        return Ok(Vec::new());
    };
    Ok(form_urlencoded::parse(query.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "v_0193c7a21b2c7d3e8f40123456789abc";

    fn rw(method: &str, path: &str) -> Result<Allowed, Denial> {
        let (path, query) = path
            .split_once('?')
            .map_or((path, None), |(p, q)| (p, Some(q)));
        check(
            method,
            &path.replace("{db}", DB),
            query,
            DB,
            Access::ReadWrite,
        )
    }

    fn ro(method: &str, path: &str) -> Result<Allowed, Denial> {
        let (path, query) = path
            .split_once('?')
            .map_or((path, None), |(p, q)| (p, Some(q)));
        check(
            method,
            &path.replace("{db}", DB),
            query,
            DB,
            Access::ReadOnly,
        )
    }

    fn route_of(result: Result<Allowed, Denial>) -> Route {
        result.unwrap().route
    }

    #[test]
    fn replication_requests_are_allowed() {
        assert_eq!(route_of(rw("GET", "/")), Route::ServerInfo);
        assert_eq!(route_of(ro("HEAD", "/")), Route::ServerInfo);
        assert_eq!(rw("GET", "/?x=1"), Err(Denial::Forbidden("server")));
        assert_eq!(rw("POST", "/"), Err(Denial::Forbidden("server")));
        assert_eq!(route_of(rw("GET", "/{db}")), Route::DbInfo);
        assert_eq!(route_of(rw("GET", "/{db}/")), Route::DbInfo);
        assert_eq!(route_of(rw("HEAD", "/{db}")), Route::DbInfo);
        assert_eq!(
            route_of(rw(
                "GET",
                "/{db}/_changes?style=all_docs&since=12-g1AAAA&limit=50&feed=longpoll&heartbeat=10000&timeout=30000&seq_interval=50"
            )),
            Route::Changes(ChangesFeed {
                feed: Feed::Longpoll,
                timeout_ms: Some(30_000),
                heartbeat_ms: Some(10_000),
            })
        );
        assert!(rw("POST", "/{db}/_changes?filter=_selector&since=0").is_ok());
        assert!(rw("POST", "/{db}/_changes?filter=_doc_ids").is_ok());
        assert_eq!(
            route_of(rw("POST", "/{db}/_all_docs?include_docs=true")),
            Route::AllDocs
        );
        assert_eq!(
            route_of(rw(
                "GET",
                "/{db}/_all_docs?startkey=%22h%3A%22&endkey=%22h%3A%EF%BF%BF%22&limit=10"
            )),
            Route::AllDocs
        );
        assert_eq!(
            route_of(rw("POST", "/{db}/_bulk_get?revs=true&latest=true")),
            Route::BulkGet
        );
        assert_eq!(route_of(rw("POST", "/{db}/_revs_diff")), Route::RevsDiff);
        let bulk = rw("POST", "/{db}/_bulk_docs").unwrap();
        assert_eq!(bulk.route, Route::BulkDocs);
        assert!(bulk.inspect_bulk_docs);
        assert_eq!(
            route_of(rw("GET", "/{db}/_local/obsydian_livesync_milestone")),
            Route::Local
        );
        assert_eq!(route_of(rw("PUT", "/{db}/_local/abc")), Route::Local);
        assert_eq!(
            route_of(rw("DELETE", "/{db}/_local/abc?rev=0-1")),
            Route::Local
        );
    }

    #[test]
    fn documents_and_attachments() {
        assert_eq!(
            route_of(rw("GET", "/{db}/h%3Aabc?revs=true&open_revs=all")),
            Route::Doc
        );
        assert_eq!(
            route_of(rw("PUT", "/{db}/folder%2Fnote.md?new_edits=false")),
            Route::Doc
        );
        assert_eq!(route_of(rw("DELETE", "/{db}/doc?rev=1-a")), Route::Doc);
        assert_eq!(
            route_of(rw("GET", "/{db}/doc/img%2F1.png")),
            Route::Attachment
        );
        assert_eq!(
            route_of(rw("GET", "/{db}/doc/dir/1.png")),
            Route::Attachment
        );
        assert_eq!(
            route_of(rw("PUT", "/{db}/doc/a.png?rev=1-a")),
            Route::Attachment
        );
        assert_eq!(rw("POST", "/{db}/doc"), Err(Denial::Forbidden("method")));
        assert_eq!(rw("POST", "/{db}"), Err(Denial::Forbidden("method")));
    }

    #[test]
    fn read_only_devices_can_read_and_checkpoint_only() {
        assert!(ro("GET", "/{db}/_changes").is_ok());
        assert!(ro("POST", "/{db}/_bulk_get").is_ok());
        assert!(ro("PUT", "/{db}/_local/checkpoint").is_ok());
        for (method, path) in [
            ("POST", "/{db}/_bulk_docs"),
            ("PUT", "/{db}/doc"),
            ("DELETE", "/{db}/doc?rev=1-a"),
            ("PUT", "/{db}/doc/att"),
            ("DELETE", "/{db}/_local/checkpoint"),
        ] {
            assert_eq!(
                ro(method, path),
                Err(Denial::Forbidden("read_only")),
                "{method} {path}"
            );
        }
    }

    #[test]
    fn everything_else_is_denied() {
        // `GET /` is answered by obsync (see `server_info`); other methods are not.
        assert_eq!(rw("PUT", "/"), Err(Denial::Forbidden("server")));
        for path in [
            "/_session",
            "/_all_dbs",
            "/_node/_local/_config",
            "/_users",
            "/_replicate",
            "/_uuids",
            "/_up",
        ] {
            assert_eq!(rw("GET", path), Err(Denial::Forbidden("server")), "{path}");
        }
        assert_eq!(rw("GET", "/v_other"), Err(Denial::Forbidden("other_db")));
        assert_eq!(
            rw("GET", "/V_0193C7A21B2C7D3E8F40123456789ABC"),
            Err(Denial::Forbidden("other_db"))
        );
        assert_eq!(route_of(rw("PUT", "/{db}")), Route::DbCreate);
        assert_eq!(route_of(rw("DELETE", "/{db}")), Route::DbReset);
        assert_eq!(ro("PUT", "/{db}"), Err(Denial::Forbidden("read_only")));
        assert_eq!(ro("DELETE", "/{db}"), Err(Denial::Forbidden("read_only")));
        assert_eq!(
            rw("DELETE", "/{db}?purge=true"),
            Err(Denial::UnsupportedParameter {
                route: "db_reset",
                parameter: "other"
            })
        );
        for path in ["/{db}/_design/chunks", "/{db}/_design/x/_view/y"] {
            assert_eq!(rw("GET", path), Err(Denial::Forbidden("design")), "{path}");
        }
        for path in [
            "/{db}/_security",
            "/{db}/_purge",
            "/{db}/_compact",
            "/{db}/_view_cleanup",
            "/{db}/_find",
            "/{db}/_index",
            "/{db}/_explain",
            "/{db}/_design_docs",
            "/{db}/_local_docs",
            "/{db}/_revs_limit",
            "/{db}/_local",
        ] {
            assert!(
                matches!(rw("POST", path), Err(Denial::Forbidden(_))),
                "{path}"
            );
        }
        // Encoded underscore still names a special resource.
        assert_eq!(
            rw("GET", "/{db}/%5Fsecurity"),
            Err(Denial::Forbidden("special"))
        );
        assert_eq!(
            rw("GET", "/{db}/%5Fdesign%2Fx"),
            Err(Denial::Forbidden("special"))
        );
        assert_eq!(rw("COPY", "/{db}/doc"), Err(Denial::Forbidden("method")));
    }

    #[test]
    fn changes_parameters_are_constrained() {
        assert_eq!(
            rw("GET", "/{db}/_changes?filter=_view&view=x/y"),
            Err(Denial::UnsupportedParameter {
                route: "changes",
                parameter: "other"
            })
        );
        assert_eq!(
            rw("GET", "/{db}/_changes?filter=_view"),
            Err(Denial::Forbidden("changes_filter"))
        );
        assert_eq!(
            rw("POST", "/{db}/_changes?filter=design%2Ffilter"),
            Err(Denial::Forbidden("changes_filter"))
        );
        assert!(matches!(
            rw("GET", "/{db}/_changes?feed=eventsource"),
            Err(Denial::BadRequest(_))
        ));
        assert!(matches!(
            rw("GET", "/{db}/_changes?timeout=60001"),
            Err(Denial::BadRequest(_))
        ));
        assert!(matches!(
            rw("GET", "/{db}/_changes?heartbeat=abc"),
            Err(Denial::BadRequest(_))
        ));
        assert!(matches!(
            rw("GET", "/{db}/_changes?limit=100001"),
            Err(Denial::BadRequest(_))
        ));
        assert!(rw("GET", "/{db}/_changes?heartbeat=true&feed=continuous").is_ok());
        assert!(
            rw(
                "GET",
                "/{db}/_changes?style=all_docs&revs=true&since=0&limit=100"
            )
            .is_ok()
        );
        assert_eq!(
            rw("GET", "/{db}?limit=1"),
            Err(Denial::UnsupportedParameter {
                route: "db_info",
                parameter: "limit"
            })
        );
        assert_eq!(
            rw("PUT", "/{db}/doc?batch=ok"),
            Err(Denial::UnsupportedParameter {
                route: "doc",
                parameter: "other"
            })
        );
    }

    #[test]
    fn malformed_paths_are_rejected() {
        for path in [
            "/{db}//doc",
            "/{db}/doc/",
            "/{db}/./doc",
            "/{db}/%2E%2E",
            "/{db}/doc/..",
            "/{db}/%FF",
            "/{db}/a%00b",
            "/v_a%2Fb/doc",
            "{db}",
        ] {
            assert!(
                matches!(rw("GET", path), Err(Denial::BadRequest(_))),
                "{path}"
            );
        }
        // An encoded slash in the database position is never our database.
        assert!(rw("GET", &format!("/{}%2F", DB)).is_err());
    }
}
