use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::config::read_regular_secret_file;
use super::{Access, Secret, UpstreamConfig, UpstreamError};
use crate::github_app::write_private;

pub const GRANTS_DIR: &str = "upstream-oauth";
const VERSION: u32 = 1;
const MAX_GRANT_BYTES: u64 = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientAuth {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "client_secret_basic")]
    Basic,
    #[serde(rename = "client_secret_post")]
    Post,
}

impl ClientAuth {
    pub fn parse(raw: &str) -> Option<ClientAuth> {
        match raw {
            "none" => Some(ClientAuth::None),
            "client_secret_basic" => Some(ClientAuth::Basic),
            "client_secret_post" => Some(ClientAuth::Post),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ClientAuth::None => "none",
            ClientAuth::Basic => "client_secret_basic",
            ClientAuth::Post => "client_secret_post",
        }
    }
}

/// `secret` is set only when the server issued it at registration. A configured secret stays in its reference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantClient {
    pub id: String,
    #[serde(default, with = "exposed_option", skip_serializing_if = "Option::is_none")]
    pub secret: Option<Secret>,
    pub auth: ClientAuth,
    pub registered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub version: u32,
    pub id: String,
    pub upstream: String,
    pub server: String,
    pub resource: String,
    pub issuer: String,
    pub token_endpoint: String,
    pub client: GrantClient,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(with = "exposed")]
    pub access_token: Secret,
    #[serde(default, with = "exposed_option", skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<Secret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub obtained_at: String,
}

mod exposed {
    use super::Secret;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &Secret, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(value.expose())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Secret, D::Error> {
        String::deserialize(d).map(Secret::new)
    }
}

mod exposed_option {
    use super::Secret;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<Secret>, s: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => s.serialize_some(v.expose()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Secret>, D::Error> {
        Ok(Option::<String>::deserialize(d)?.map(Secret::new))
    }
}

impl Grant {
    pub const VERSION: u32 = VERSION;

    pub fn secrets(&self) -> Vec<Secret> {
        [Some(&self.access_token), self.refresh_token.as_ref(), self.client.secret.as_ref()]
            .into_iter()
            .flatten()
            .flat_map(secret_forms)
            .collect()
    }

    pub fn access(&self) -> Result<Access, String> {
        let expires_at = match &self.expires_at {
            Some(raw) => Some(raw.parse::<Timestamp>().map_err(|_| "the saved sign-in has a bad expiry".to_string())?),
            None => None,
        };
        Ok(Access { token: self.access_token.clone(), expires_at })
    }
}

/// The value as it is, and as a form body carries it when that differs.
pub fn secret_forms(secret: &Secret) -> Vec<Secret> {
    let raw = secret.expose();
    let encoded = form_encoded(raw);
    let mut out = vec![secret.clone()];
    if encoded != raw {
        out.push(Secret::new(encoded));
    }
    out
}

pub fn form_encoded(raw: &str) -> String {
    let mut url = reqwest::Url::parse("http://localhost/").expect("a literal URL");
    url.query_pairs_mut().append_pair("v", raw);
    url.query().and_then(|q| q.strip_prefix("v=")).unwrap_or_default().to_string()
}

pub fn login_command(name: &str) -> String {
    format!("inspan upstream login {name}")
}

pub fn needs_login(name: &str, reason: &str) -> UpstreamError {
    UpstreamError::NeedsAuth(format!("{name}: {reason}; run `{}`", login_command(name)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    NotSignedIn,
    OtherServer,
    Expired,
    Unreadable(String),
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Missing::NotSignedIn => f.write_str("not signed in"),
            Missing::OtherServer => f.write_str("the saved sign-in is for another server URL"),
            Missing::Expired => f.write_str("the sign-in expired"),
            Missing::Unreadable(why) => write!(f, "cannot read the saved sign-in ({why})"),
        }
    }
}

/// One owner-only file per upstream, in the state directory beside the store.
#[derive(Clone, Debug, Default)]
pub struct GrantStore {
    dir: Option<PathBuf>,
}

impl GrantStore {
    pub fn none() -> GrantStore {
        GrantStore::default()
    }

    pub fn under(state_dir: &Path) -> GrantStore {
        GrantStore { dir: Some(state_dir.join(GRANTS_DIR)) }
    }

    pub fn beside(store: &Path) -> GrantStore {
        match store.parent() {
            Some(dir) if store != Path::new(":memory:") => GrantStore::under(dir),
            _ => GrantStore::none(),
        }
    }

    pub fn path(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("grant-{name}.json")))
    }

    fn read(&self, name: &str) -> Result<Grant, Missing> {
        let path = self.path(name).ok_or(Missing::NotSignedIn)?;
        let text = match read_regular_secret_file(&path, Some(MAX_GRANT_BYTES)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Missing::NotSignedIn),
            Err(e) => return Err(Missing::Unreadable(e.kind().to_string())),
        };
        let grant: Grant =
            serde_json::from_str(&text).map_err(|_| Missing::Unreadable("it is not a valid grant file".into()))?;
        if grant.version != VERSION {
            return Err(Missing::Unreadable(format!("it has version {}", grant.version)));
        }
        Ok(grant)
    }

    /// The grant this upstream may send to its configured server now, or why it has none.
    pub fn usable(&self, config: &UpstreamConfig) -> Result<Grant, Missing> {
        let grant = self.read(&config.name)?;
        let server = config.http.as_ref().and_then(|h| reqwest::Url::parse(&h.url).ok());
        if grant.upstream != config.name || Some(&grant.server) != server.map(String::from).as_ref() {
            return Err(Missing::OtherServer);
        }
        let access = grant.access().map_err(Missing::Unreadable)?;
        if access.expired() { Err(Missing::Expired) } else { Ok(grant) }
    }

    pub fn secrets(&self, name: &str) -> Vec<Secret> {
        self.read(name).map(|g| g.secrets()).unwrap_or_default()
    }

    pub fn save(&self, grant: &Grant) -> Result<(), String> {
        let path = self.path(&grant.upstream).ok_or("this inspan has no state directory to keep a sign-in in")?;
        let text = serde_json::to_vec_pretty(grant).map_err(|_| "cannot write the sign-in as JSON".to_string())?;
        write_private(&path, &text).map_err(|e| format!("cannot save the sign-in: {}", e.kind()))
    }

    pub fn remove(&self, name: &str) -> Result<bool, String> {
        let Some(path) = self.path(name) else { return Ok(false) };
        match std::fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("cannot delete the saved sign-in: {}", e.kind())),
        }
    }
}
