//! Operations client using the CouchDB admin identity. Used only by the
//! reconciler and the admin plane, never on the sync path.

use std::{
    collections::BTreeSet,
    fmt,
    time::{Duration, Instant},
};

use http::{HeaderValue, Method, StatusCode};
use serde::{Deserialize, Serialize};
use url::Url;

use super::{
    CouchError,
    transport::{self, HttpClient, Response},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const USER_PREFIX: &str = "org.couchdb.user:";

/// One side of a database `_security` object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityGroup {
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub roles: Vec<String>,
}

/// A database `_security` object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Security {
    #[serde(default)]
    pub admins: SecurityGroup,
    #[serde(default)]
    pub members: SecurityGroup,
}

impl Security {
    /// No database admins besides server admins; exactly `members` may read
    /// and write. Never call with an empty set: CouchDB treats a database
    /// without members as readable by every user.
    pub fn members_only<'a>(members: impl IntoIterator<Item = &'a str>) -> Self {
        let names: BTreeSet<&str> = members.into_iter().collect();
        Self {
            admins: SecurityGroup::default(),
            members: SecurityGroup {
                names: names.into_iter().map(str::to_owned).collect(),
                roles: Vec::new(),
            },
        }
    }

    /// Compares ignoring order and duplicates.
    pub fn equivalent(&self, other: &Self) -> bool {
        fn set(values: &[String]) -> BTreeSet<&str> {
            values.iter().map(String::as_str).collect()
        }
        let same = |a: &SecurityGroup, b: &SecurityGroup| {
            set(&a.names) == set(&b.names) && set(&a.roles) == set(&b.roles)
        };
        same(&self.admins, &other.admins) && same(&self.members, &other.members)
    }
}

/// The parts of a `_users` document the reconciler cares about.
#[derive(Debug, Clone, Deserialize)]
pub struct UserDoc {
    #[serde(rename = "_rev")]
    pub rev: String,
    #[serde(default)]
    pub roles: Vec<String>,
}

/// Result of accessing a database as a storage account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// Credentials accepted and the account is a member.
    Ok,
    /// Unknown account or wrong password.
    Unauthorized,
    /// Valid account that is not a member.
    Forbidden,
    /// The database does not exist.
    Missing,
}

#[derive(Clone)]
pub struct CouchAdmin {
    client: HttpClient,
    base: Url,
    auth: HeaderValue,
    timeout: Duration,
}

impl fmt::Debug for CouchAdmin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CouchAdmin")
            .field("base", &self.base.as_str())
            .finish_non_exhaustive()
    }
}

impl CouchAdmin {
    pub fn new(base: Url, admin_user: &str, admin_password: &str) -> Result<Self, CouchError> {
        if base.scheme() != "http" {
            return Err(CouchError::InvalidUrl(
                "only http:// is supported; CouchDB must stay on the internal network".to_owned(),
            ));
        }
        Ok(Self {
            client: transport::client(),
            base,
            auth: transport::basic_auth(admin_user, admin_password),
            timeout: REQUEST_TIMEOUT,
        })
    }

    /// Limits each request to `timeout` instead of the default 30 seconds,
    /// e.g. for one-shot diagnostics.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    async fn call(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&serde_json::Value>,
    ) -> Result<Response, CouchError> {
        let url = transport::url(&self.base, segments)?;
        let response = transport::send(
            &self.client,
            method.clone(),
            &url,
            &self.auth,
            body,
            self.timeout,
        )
        .await?;
        if response.status == StatusCode::UNAUTHORIZED {
            return Err(CouchError::AdminRejected);
        }
        Ok(response)
    }

    fn unexpected(method: &Method, segments: &[&str], response: &Response) -> CouchError {
        let path = format!("/{}", segments.join("/"));
        if response.status == StatusCode::CONFLICT {
            return CouchError::Conflict {
                method: method.to_string(),
                path,
            };
        }
        CouchError::Status {
            method: method.to_string(),
            path,
            status: response.status.as_u16(),
            reason: transport::reason(&response.body),
        }
    }

    fn parse<T: serde::de::DeserializeOwned>(
        method: &Method,
        segments: &[&str],
        response: &Response,
    ) -> Result<T, CouchError> {
        serde_json::from_slice(&response.body).map_err(|e| CouchError::InvalidResponse {
            method: method.to_string(),
            path: format!("/{}", segments.join("/")),
            reason: e.to_string(),
        })
    }

    /// `GET /`: the CouchDB version.
    pub async fn version(&self) -> Result<String, CouchError> {
        #[derive(Deserialize)]
        struct Welcome {
            version: String,
        }
        let response = self.call(Method::GET, &[], None).await?;
        if response.status != StatusCode::OK {
            return Err(Self::unexpected(&Method::GET, &[], &response));
        }
        Ok(Self::parse::<Welcome>(&Method::GET, &[], &response)?.version)
    }

    /// Polls `GET /` until CouchDB answers with the admin credentials
    /// accepted, or `timeout` elapses. Returns the version.
    pub async fn wait_ready(&self, timeout: Duration) -> Result<String, CouchError> {
        let deadline = Instant::now() + timeout;
        let mut delay = Duration::from_millis(250);
        loop {
            match self.version().await {
                Ok(version) => return Ok(version),
                // The admin may be written moments after the port opens.
                Err(error @ (CouchError::Unreachable { .. } | CouchError::AdminRejected))
                | Err(error @ CouchError::Status { .. }) => {
                    if Instant::now() + delay >= deadline {
                        return Err(error);
                    }
                    tracing::debug!(%error, "waiting for CouchDB");
                }
                Err(error) => return Err(error),
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(5));
        }
    }

    /// Creates a database; `false` when it already existed.
    pub async fn ensure_db(&self, db: &str) -> Result<bool, CouchError> {
        let response = self.call(Method::PUT, &[db], None).await?;
        match response.status {
            StatusCode::CREATED | StatusCode::ACCEPTED => Ok(true),
            StatusCode::PRECONDITION_FAILED => Ok(false),
            _ => Err(Self::unexpected(&Method::PUT, &[db], &response)),
        }
    }

    /// Deletes a database; `false` when it did not exist.
    pub async fn delete_db(&self, db: &str) -> Result<bool, CouchError> {
        let response = self.call(Method::DELETE, &[db], None).await?;
        match response.status {
            StatusCode::OK | StatusCode::ACCEPTED => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            _ => Err(Self::unexpected(&Method::DELETE, &[db], &response)),
        }
    }

    /// `GET /{db}`: database information (document count, sizes, ...);
    /// `None` when the database does not exist.
    pub async fn db_info(&self, db: &str) -> Result<Option<serde_json::Value>, CouchError> {
        let response = self.call(Method::GET, &[db], None).await?;
        match response.status {
            StatusCode::OK => Self::parse(&Method::GET, &[db], &response).map(Some),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::unexpected(&Method::GET, &[db], &response)),
        }
    }

    /// `POST /{db}/_compact`: starts compaction; CouchDB runs it in the
    /// background and reports `compact_running` in [`Self::db_info`].
    pub async fn compact(&self, db: &str) -> Result<(), CouchError> {
        let path = [db, "_compact"];
        let response = self
            .call(Method::POST, &path, Some(&serde_json::json!({})))
            .await?;
        match response.status {
            StatusCode::OK | StatusCode::ACCEPTED => Ok(()),
            _ => Err(Self::unexpected(&Method::POST, &path, &response)),
        }
    }

    /// Writes a document; test helper.
    #[cfg(test)]
    pub(crate) async fn put_doc(
        &self,
        db: &str,
        id: &str,
        doc: &serde_json::Value,
    ) -> Result<(), CouchError> {
        let response = self.call(Method::PUT, &[db, id], Some(doc)).await?;
        match response.status {
            StatusCode::CREATED | StatusCode::ACCEPTED => Ok(()),
            _ => Err(Self::unexpected(&Method::PUT, &[db, id], &response)),
        }
    }

    pub async fn security(&self, db: &str) -> Result<Security, CouchError> {
        let segments = [db, "_security"];
        let response = self.call(Method::GET, &segments, None).await?;
        if response.status != StatusCode::OK {
            return Err(Self::unexpected(&Method::GET, &segments, &response));
        }
        Self::parse(&Method::GET, &segments, &response)
    }

    pub async fn set_security(&self, db: &str, security: &Security) -> Result<(), CouchError> {
        let segments = [db, "_security"];
        let body = serde_json::to_value(security).map_err(|e| CouchError::InvalidResponse {
            method: "PUT".to_owned(),
            path: format!("/{db}/_security"),
            reason: e.to_string(),
        })?;
        let response = self.call(Method::PUT, &segments, Some(&body)).await?;
        if response.status != StatusCode::OK {
            return Err(Self::unexpected(&Method::PUT, &segments, &response));
        }
        Ok(())
    }

    pub async fn user(&self, name: &str) -> Result<Option<UserDoc>, CouchError> {
        let id = format!("{USER_PREFIX}{name}");
        let segments = ["_users", id.as_str()];
        let response = self.call(Method::GET, &segments, None).await?;
        match response.status {
            StatusCode::OK => Self::parse(&Method::GET, &segments, &response).map(Some),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::unexpected(&Method::GET, &segments, &response)),
        }
    }

    /// Creates the user (`rev` = `None`) or replaces its document, setting
    /// the password and clearing roles.
    pub async fn put_user(
        &self,
        name: &str,
        password: &str,
        rev: Option<&str>,
    ) -> Result<(), CouchError> {
        let id = format!("{USER_PREFIX}{name}");
        let segments = ["_users", id.as_str()];
        let mut body = serde_json::json!({
            "name": name,
            "password": password,
            "roles": [],
            "type": "user",
        });
        if let Some(rev) = rev {
            body["_rev"] = rev.into();
        }
        let response = self.call(Method::PUT, &segments, Some(&body)).await;
        drop(body);
        let response = response?;
        match response.status {
            StatusCode::CREATED | StatusCode::ACCEPTED => Ok(()),
            _ => Err(Self::unexpected(&Method::PUT, &segments, &response)),
        }
    }

    /// Deletes the user; `false` when it did not exist.
    pub async fn delete_user(&self, name: &str) -> Result<bool, CouchError> {
        let Some(user) = self.user(name).await? else {
            return Ok(false);
        };
        let id = format!("{USER_PREFIX}{name}");
        let mut url = transport::url(&self.base, &["_users", &id])?;
        url.query_pairs_mut().append_pair("rev", &user.rev);
        let response = transport::send(
            &self.client,
            Method::DELETE,
            &url,
            &self.auth,
            None,
            self.timeout,
        )
        .await?;
        match response.status {
            StatusCode::OK | StatusCode::ACCEPTED => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            StatusCode::UNAUTHORIZED => Err(CouchError::AdminRejected),
            _ => Err(Self::unexpected(
                &Method::DELETE,
                &["_users", &id],
                &response,
            )),
        }
    }

    /// A node configuration value; `None` when unset.
    pub async fn config(&self, section: &str, key: &str) -> Result<Option<String>, CouchError> {
        let segments = ["_node", "_local", "_config", section, key];
        let response = self.call(Method::GET, &segments, None).await?;
        match response.status {
            StatusCode::OK => Self::parse(&Method::GET, &segments, &response).map(Some),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::unexpected(&Method::GET, &segments, &response)),
        }
    }

    pub async fn set_config(
        &self,
        section: &str,
        key: &str,
        value: &str,
    ) -> Result<(), CouchError> {
        let segments = ["_node", "_local", "_config", section, key];
        let body = serde_json::Value::String(value.to_owned());
        let response = self.call(Method::PUT, &segments, Some(&body)).await?;
        if response.status != StatusCode::OK {
            return Err(Self::unexpected(&Method::PUT, &segments, &response));
        }
        Ok(())
    }

    /// `GET /{db}` as a storage account: verifies in one request that the
    /// account exists, its password matches and it is a member.
    pub async fn probe(
        &self,
        db: &str,
        username: &str,
        password: &str,
    ) -> Result<Probe, CouchError> {
        let url = transport::url(&self.base, &[db])?;
        let auth = transport::basic_auth(username, password);
        let response =
            transport::send(&self.client, Method::GET, &url, &auth, None, self.timeout).await?;
        match response.status {
            StatusCode::OK => Ok(Probe::Ok),
            StatusCode::UNAUTHORIZED => Ok(Probe::Unauthorized),
            StatusCode::FORBIDDEN => Ok(Probe::Forbidden),
            StatusCode::NOT_FOUND => Ok(Probe::Missing),
            _ => Err(Self::unexpected(&Method::GET, &[db], &response)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_only_security() {
        let security = Security::members_only(["sa_b", "sa_a", "sa_b"]);
        assert_eq!(security.members.names, ["sa_a", "sa_b"]);
        assert!(security.admins.names.is_empty() && security.admins.roles.is_empty());
        assert_eq!(
            serde_json::to_value(&security).unwrap(),
            serde_json::json!({
                "admins": {"names": [], "roles": []},
                "members": {"names": ["sa_a", "sa_b"], "roles": []},
            })
        );
    }

    #[test]
    fn security_equivalence_ignores_order_and_missing_fields() {
        let desired = Security::members_only(["sa_a", "sa_b"]);
        let actual: Security =
            serde_json::from_str(r#"{"members":{"names":["sa_b","sa_a"]}}"#).unwrap();
        assert!(desired.equivalent(&actual));

        // CouchDB's default for a new database: admins only.
        let default: Security = serde_json::from_str(
            r#"{"members":{"roles":["_admin"]},"admins":{"roles":["_admin"]}}"#,
        )
        .unwrap();
        assert!(!desired.equivalent(&default));
        assert!(!desired.equivalent(&Security::members_only(["sa_a"])));
    }

    #[test]
    fn https_is_refused() {
        let url = Url::parse("https://couchdb:5984").unwrap();
        assert!(matches!(
            CouchAdmin::new(url, "admin", "pw"),
            Err(CouchError::InvalidUrl(_))
        ));
    }
}
