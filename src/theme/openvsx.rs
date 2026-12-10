use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use futures_util::StreamExt;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::vsix::{self, MAX_THEMES, VsixTheme};

pub const ORIGIN: &str = "https://open-vsx.org";
pub const HOSTS: [&str; 2] = ["open-vsx.org", "openvsx.eclipsecontent.org"];
pub const LICENSES: [&str; 9] =
    ["0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "CC0-1.0", "ISC", "MIT", "MPL-2.0", "Unlicense"];

pub const SEARCH_MAX: usize = 512 * 1024;
pub const DETAIL_MAX: usize = 256 * 1024;
pub const CHECKSUM_MAX: usize = 256;
pub const VSIX_MAX: usize = 20 * 1024 * 1024;
pub const ICON_MAX: usize = 128 * 1024;
pub const INSTALL_BODY_MAX: usize = 1024;
pub const PAGE_SIZE: u32 = 16;
const MAX_OFFSET: u32 = 1_000;
const MAX_QUERY: usize = 100;
const MAX_HOPS: usize = 5;
const MAX_DESCRIPTION: usize = 300;
const PROBES_AT_ONCE: usize = 6;
const INSTALLS_AT_ONCE: usize = 2;

#[derive(Clone, Copy, Debug)]
pub struct Deadlines {
    pub request: Duration,
    pub download: Duration,
    pub search: Duration,
    pub install: Duration,
}

impl Default for Deadlines {
    fn default() -> Self {
        Deadlines {
            request: Duration::from_secs(10),
            download: Duration::from_secs(60),
            search: Duration::from_secs(25),
            install: Duration::from_secs(120),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum OpenVsxError {
    Invalid(String),
    Missing(String),
    Refused(String),
    Upstream(String),
    Timeout(String),
}

impl fmt::Display for OpenVsxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenVsxError::Invalid(m)
            | OpenVsxError::Missing(m)
            | OpenVsxError::Refused(m)
            | OpenVsxError::Upstream(m)
            | OpenVsxError::Timeout(m) => f.write_str(m),
        }
    }
}

use OpenVsxError::{Invalid, Missing, Refused, Timeout, Upstream};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct OpenVsxInstallBody {
    pub namespace: String,
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OpenVsxResult {
    pub namespace: String,
    pub name: String,
    pub version: String,
    pub display_name: String,
    pub description: String,
    pub license: String,
    pub downloads: u64,
    pub themes: u32,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OpenVsxSearch {
    pub query: String,
    pub offset: u32,
    pub next_offset: Option<u32>,
    pub results: Vec<OpenVsxResult>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OpenVsxInstall {
    pub namespace: String,
    pub name: String,
    pub version: String,
    pub display_name: String,
    pub license: String,
    pub icon: Option<String>,
    pub themes: Vec<VsixTheme>,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Namespace,
    Name,
}

fn valid_name(s: &str, kind: Kind) -> bool {
    let extra = |b: u8| match kind {
        Kind::Namespace => b == b'-' || b == b'_',
        Kind::Name => b == b'-' || b == b'_' || b == b'.',
    };
    (1..=128).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || extra(b))
        && !s.contains("..")
}

fn valid_version(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
        && !s.contains("..")
}

pub fn check_install(body: &OpenVsxInstallBody) -> Result<(), OpenVsxError> {
    if !valid_name(&body.namespace, Kind::Namespace) {
        return Err(Invalid(format!("namespace {:?} is not an Open VSX namespace", body.namespace)));
    }
    if !valid_name(&body.name, Kind::Name) {
        return Err(Invalid(format!("name {:?} is not an Open VSX extension name", body.name)));
    }
    if !valid_version(&body.version) {
        return Err(Invalid(format!("version {:?} is not a version", body.version)));
    }
    Ok(())
}

pub fn check_query(query: &str, offset: u32) -> Result<String, OpenVsxError> {
    let q = query.trim();
    if q.chars().count() > MAX_QUERY {
        return Err(Invalid(format!("the search is over {MAX_QUERY} characters")));
    }
    if q.chars().any(char::is_control) {
        return Err(Invalid("the search holds a control character".into()));
    }
    if offset > MAX_OFFSET {
        return Err(Invalid(format!("offset is over {MAX_OFFSET}")));
    }
    Ok(q.to_string())
}

pub fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|h| HOSTS.contains(&h))
}

fn api(segments: &[&str]) -> Url {
    let mut url = Url::parse(ORIGIN).expect("the fixed origin");
    url.path_segments_mut().expect("an https base").push("api").extend(segments);
    url
}

fn file_url(b: &OpenVsxInstallBody, file: &[&str]) -> Url {
    let mut segs = vec![b.namespace.as_str(), b.name.as_str(), b.version.as_str(), "file"];
    segs.extend_from_slice(file);
    api(&segs)
}

fn icon_path(detail: &Value, b: &OpenVsxInstallBody) -> Option<Vec<String>> {
    let given = Url::parse(detail.pointer("/files/icon")?.as_str()?).ok()?;
    if !allowed(&given) || given.host_str() != Some(HOSTS[0]) || given.query().is_some() {
        return None;
    }
    let prefix = file_url(b, &[]);
    let rest = given.path().strip_prefix(prefix.path())?.strip_prefix('/')?;
    let segs: Vec<String> = rest.split('/').map(str::to_string).collect();
    let safe = |s: &String| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    let last = segs.last()?.to_ascii_lowercase();
    let image = [".png", ".jpg", ".jpeg", ".webp"].iter().any(|e| last.ends_with(e));
    (image && segs.iter().all(safe)).then_some(segs)
}

fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn license_of(v: &Value) -> Option<&str> {
    v.get("license").and_then(Value::as_str)
}

fn allowlisted(license: Option<&str>) -> Option<&str> {
    license.filter(|l| LICENSES.contains(l))
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn matches_detail(detail: &Value, b: &OpenVsxInstallBody) -> bool {
    let field = |k: &str| detail.get(k).and_then(Value::as_str).unwrap_or("");
    same(field("namespace"), &b.namespace) && same(field("name"), &b.name) && field("version") == b.version
}

fn canonical(detail: &Value, b: OpenVsxInstallBody) -> OpenVsxInstallBody {
    let field = |k: &str| detail.get(k).and_then(Value::as_str).map(str::to_string);
    let listed = OpenVsxInstallBody {
        namespace: field("namespace").unwrap_or_default(),
        name: field("name").unwrap_or_default(),
        version: b.version.clone(),
    };
    if check_install(&listed).is_ok() { listed } else { b }
}

fn theme_count(manifest: &Value) -> usize {
    manifest.pointer("/contributes/themes").and_then(Value::as_array).map_or(0, Vec::len)
}

fn text(v: &Value, key: &str, max: usize) -> String {
    v.get(key).and_then(Value::as_str).map(|s| vsix::clean(s, max)).unwrap_or_default()
}

#[cfg(feature = "test-faults")]
#[derive(Clone, Copy, Debug)]
struct TestRoute {
    addr: std::net::SocketAddr,
}

pub struct OpenVsx {
    http: reqwest::Client,
    deadlines: std::sync::RwLock<Deadlines>,
    installs: Arc<Semaphore>,
    #[cfg(feature = "test-faults")]
    route: std::sync::RwLock<Option<TestRoute>>,
}

impl Default for OpenVsx {
    fn default() -> Self {
        OpenVsx::new()
    }
}

impl OpenVsx {
    pub fn new() -> OpenVsx {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("inspan/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .no_proxy()
            .build()
            .expect("an HTTP client");
        OpenVsx {
            http,
            deadlines: std::sync::RwLock::new(Deadlines::default()),
            installs: Arc::new(Semaphore::new(INSTALLS_AT_ONCE)),
            #[cfg(feature = "test-faults")]
            route: std::sync::RwLock::new(None),
        }
    }

    #[cfg(feature = "test-faults")]
    pub fn route_to(&self, addr: std::net::SocketAddr, deadlines: Deadlines) {
        *self.route.write().expect("route lock") = Some(TestRoute { addr });
        *self.deadlines.write().expect("deadline lock") = deadlines;
    }

    fn deadlines(&self) -> Deadlines {
        *self.deadlines.read().expect("deadline lock")
    }

    fn request(&self, url: &Url) -> reqwest::RequestBuilder {
        #[cfg(feature = "test-faults")]
        if let Some(route) = *self.route.read().expect("route lock") {
            let mut local = url.clone();
            let _ = local.set_scheme("http");
            let _ = local.set_ip_host(route.addr.ip());
            let _ = local.set_port(Some(route.addr.port()));
            return self.http.get(local).header(reqwest::header::HOST, url.host_str().unwrap_or_default());
        }
        self.http.get(url.clone())
    }

    async fn fetch(&self, url: Url, cap: usize, deadline: Duration, what: &str) -> Result<Vec<u8>, OpenVsxError> {
        match tokio::time::timeout(deadline, self.fetch_hops(url, cap, what)).await {
            Ok(r) => r,
            Err(_) => Err(Timeout(format!("Open VSX did not send the {what} within {}s", deadline.as_secs_f32()))),
        }
    }

    async fn fetch_hops(&self, mut url: Url, cap: usize, what: &str) -> Result<Vec<u8>, OpenVsxError> {
        for hop in 0..=MAX_HOPS {
            if hop > 0 && url.host_str() != Some(HOSTS[1]) {
                return Err(Refused(format!(
                    "Open VSX redirected the {what} to {}, not openvsx.eclipsecontent.org",
                    url.host_str().unwrap_or("an unnamed host")
                )));
            }
            if !allowed(&url) {
                return Err(Refused(format!(
                    "Open VSX sent the {what} to {}, which is not open-vsx.org or openvsx.eclipsecontent.org",
                    url.host_str().unwrap_or("an unnamed host")
                )));
            }
            let resp = self
                .request(&url)
                .send()
                .await
                .map_err(|e| Upstream(format!("could not reach Open VSX for the {what}: {}", e.without_url())))?;
            let status = resp.status();
            if status.is_redirection() {
                let next = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .and_then(|l| url.join(l).ok())
                    .ok_or_else(|| Upstream(format!("Open VSX redirected the {what} without a usable Location")))?;
                url = next;
                continue;
            }
            if status == StatusCode::NOT_FOUND {
                return Err(Missing(format!("Open VSX has no {what}")));
            }
            if !status.is_success() {
                return Err(Upstream(format!("Open VSX answered {status} for the {what}")));
            }
            return read_capped(resp, cap, what).await;
        }
        Err(Upstream(format!("Open VSX redirected the {what} more than {MAX_HOPS} times")))
    }

    async fn fetch_json(&self, url: Url, cap: usize, what: &str) -> Result<Value, OpenVsxError> {
        let bytes = self.fetch(url, cap, self.deadlines().request, what).await?;
        serde_json::from_slice(&bytes).map_err(|_| Upstream(format!("Open VSX sent a {what} that is not JSON")))
    }

    async fn icon(&self, detail: &Value, b: &OpenVsxInstallBody) -> Option<String> {
        let segs = icon_path(detail, b)?;
        let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
        let bytes = self.fetch(file_url(b, &refs), ICON_MAX, self.deadlines().request, "icon").await.ok()?;
        let mime = sniff(&bytes)?;
        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
    }

    pub async fn search(&self, query: &str, offset: u32) -> Result<OpenVsxSearch, OpenVsxError> {
        let query = check_query(query, offset)?;
        let deadline = self.deadlines().search;
        match tokio::time::timeout(deadline, self.search_inner(query, offset)).await {
            Ok(r) => r,
            Err(_) => Err(Timeout(format!("the Open VSX search took over {}s", deadline.as_secs_f32()))),
        }
    }

    async fn search_inner(&self, query: String, offset: u32) -> Result<OpenVsxSearch, OpenVsxError> {
        let mut url = api(&["-", "search"]);
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("category", "Themes").append_pair("size", &PAGE_SIZE.to_string());
            q.append_pair("offset", &offset.to_string());
            if query.is_empty() {
                q.append_pair("sortBy", "downloadCount").append_pair("sortOrder", "desc");
            } else {
                q.append_pair("query", &query);
            }
        }
        let bytes = self.fetch(url, SEARCH_MAX, self.deadlines().request, "search results").await?;
        let found: Value = serde_json::from_slice(&bytes)
            .map_err(|_| Upstream("Open VSX sent search results that are not JSON".into()))?;
        let hits = found.get("extensions").and_then(Value::as_array).cloned().unwrap_or_default();
        let total = found.get("totalSize").and_then(Value::as_u64).unwrap_or(0);
        let wanted: Vec<OpenVsxInstallBody> = hits
            .iter()
            .take(PAGE_SIZE as usize)
            .filter_map(|h| {
                let field = |k: &str| h.get(k).and_then(Value::as_str).map(str::to_string);
                let b = OpenVsxInstallBody {
                    namespace: field("namespace")?,
                    name: field("name")?,
                    version: field("version")?,
                };
                check_install(&b).ok().map(|_| b)
            })
            .collect();
        let probed: Vec<Result<Option<OpenVsxResult>, OpenVsxError>> = futures_util::stream::iter(wanted)
            .map(|b| async move { self.probe(b).await })
            .buffered(PROBES_AT_ONCE)
            .collect()
            .await;
        let answered = probed.iter().filter(|p| p.is_ok()).count();
        let mut results = Vec::new();
        let mut failed = None;
        for p in probed {
            match p {
                Ok(r) => results.extend(r),
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        if let (0, Some(e)) = (answered, failed) {
            return Err(e);
        }
        let seen = u64::from(offset) + hits.len() as u64;
        let next_offset = (seen < total && !hits.is_empty() && seen <= u64::from(MAX_OFFSET))
            .then(|| u32::try_from(seen).unwrap_or(MAX_OFFSET));
        Ok(OpenVsxSearch { query, offset, next_offset, results })
    }

    async fn probe(&self, b: OpenVsxInstallBody) -> Result<Option<OpenVsxResult>, OpenVsxError> {
        let detail = self.fetch_json(api(&[&b.namespace, &b.name, &b.version]), DETAIL_MAX, "extension detail").await?;
        if !matches_detail(&detail, &b) {
            return Ok(None);
        }
        let Some(license) = allowlisted(license_of(&detail)).map(str::to_string) else { return Ok(None) };
        let manifest = self.fetch_json(file_url(&b, &["package.json"]), DETAIL_MAX, "manifest").await?;
        if license_of(&manifest) != Some(license.as_str()) {
            return Ok(None);
        }
        let themes = theme_count(&manifest);
        if !(1..=MAX_THEMES).contains(&themes) {
            return Ok(None);
        }
        let icon = self.icon(&detail, &b).await;
        Ok(Some(OpenVsxResult {
            display_name: Some(text(&detail, "displayName", 128))
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| b.name.clone()),
            description: text(&detail, "description", MAX_DESCRIPTION),
            downloads: detail.get("downloadCount").and_then(Value::as_u64).unwrap_or(0),
            themes: themes as u32,
            license,
            icon,
            namespace: b.namespace,
            name: b.name,
            version: b.version,
        }))
    }

    pub async fn install(&self, b: OpenVsxInstallBody) -> Result<OpenVsxInstall, OpenVsxError> {
        check_install(&b)?;
        let deadline = self.deadlines().install;
        let run = async {
            let permit = self
                .installs
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| Upstream("the installer is shutting down".into()))?;
            self.install_inner(b, permit).await
        };
        match tokio::time::timeout(deadline, run).await {
            Ok(r) => r,
            Err(_) => Err(Timeout(format!("the Open VSX install took over {}s", deadline.as_secs_f32()))),
        }
    }

    async fn install_inner(
        &self,
        b: OpenVsxInstallBody,
        permit: OwnedSemaphorePermit,
    ) -> Result<OpenVsxInstall, OpenVsxError> {
        let detail = self.fetch_json(api(&[&b.namespace, &b.name, &b.version]), DETAIL_MAX, "extension detail").await?;
        if !matches_detail(&detail, &b) {
            return Err(Upstream(format!(
                "Open VSX answered with a different extension than {}.{} {}",
                b.namespace, b.name, b.version
            )));
        }
        let b = canonical(&detail, b);
        let listed = license_of(&detail);
        let Some(license) = allowlisted(listed).map(str::to_string) else {
            return Err(Refused(format!(
                "the extension's license {} is not on the allowlist ({})",
                listed.map_or("is missing and".to_string(), |l| format!("{l:?}")),
                LICENSES.join(", ")
            )));
        };
        let manifest = self.fetch_json(file_url(&b, &["package.json"]), DETAIL_MAX, "manifest").await?;
        if license_of(&manifest) != Some(license.as_str()) {
            return Err(Refused(format!(
                "the manifest's license {:?} does not match the listed license {license:?}",
                license_of(&manifest).unwrap_or("")
            )));
        }
        let artifact = format!("{}.{}-{}", b.namespace, b.name, b.version);
        let sum = self
            .fetch(file_url(&b, &[&format!("{artifact}.sha256")]), CHECKSUM_MAX, self.deadlines().request, "checksum")
            .await?;
        let expected = String::from_utf8_lossy(&sum).split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if expected.len() != 64 || !expected.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Upstream("Open VSX sent a checksum that is not a SHA-256".into()));
        }
        let bytes = self
            .fetch(file_url(&b, &[&format!("{artifact}.vsix")]), VSIX_MAX, self.deadlines().download, "VSIX")
            .await?;
        let actual: String = Sha256::digest(&bytes).iter().map(|x| format!("{x:02x}")).collect();
        if actual != expected {
            return Err(Refused("the VSIX does not match the checksum Open VSX lists for it".into()));
        }
        let (read, _permit) = tokio::task::spawn_blocking(move || (vsix::read_extension(&bytes), permit))
            .await
            .map_err(|e| Upstream(format!("the VSIX reader stopped: {e}")))?;
        let packaged = read.map_err(Refused)?;
        if !same(&packaged.publisher, &b.namespace) || !same(&packaged.name, &b.name) || packaged.version != b.version {
            return Err(Refused(format!(
                "the VSIX packages {}.{} {}, not {}.{} {}",
                packaged.publisher, packaged.name, packaged.version, b.namespace, b.name, b.version
            )));
        }
        if packaged.license.as_deref() != Some(license.as_str()) {
            return Err(Refused(format!(
                "the packaged license {:?} does not match the listed license {license:?}",
                packaged.license.as_deref().unwrap_or("")
            )));
        }
        let icon = self.icon(&detail, &b).await;
        Ok(OpenVsxInstall {
            display_name: Some(text(&detail, "displayName", 128))
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| b.name.clone()),
            license,
            icon,
            themes: packaged.themes,
            namespace: b.namespace,
            name: b.name,
            version: b.version,
        })
    }
}

async fn read_capped(resp: reqwest::Response, cap: usize, what: &str) -> Result<Vec<u8>, OpenVsxError> {
    let over = || Refused(format!("the {what} ran over the {} limit", size(cap)));
    if resp.content_length().is_some_and(|n| n > cap as u64) {
        return Err(over());
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| Upstream(format!("the {what} stopped mid-way: {}", e.without_url())))?;
        if out.len() + chunk.len() > cap {
            return Err(over());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{} MiB", n / (1024 * 1024))
    } else if n >= 1024 {
        format!("{} KiB", n / 1024)
    } else {
        format!("{n}-byte")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(namespace: &str, name: &str, version: &str) -> OpenVsxInstallBody {
        OpenVsxInstallBody { namespace: namespace.into(), name: name.into(), version: version.into() }
    }

    #[test]
    fn names_that_could_leave_the_path_are_refused() {
        assert!(check_install(&body("dracula-theme", "theme-dracula", "2.25.1")).is_ok());
        assert!(check_install(&body("acme", "night.owl", "1.0.0-beta.2+build.5")).is_ok());
        for (ns, name, v) in [
            ("..", "x", "1.0.0"),
            ("acme", "../x", "1.0.0"),
            ("acme/evil", "x", "1.0.0"),
            ("acme", "x", "1.0.0/../../y"),
            ("acme", "x", "latest"),
            ("acme", "x?y", "1.0.0"),
            ("", "x", "1.0.0"),
            ("acme.org", "x", "1.0.0"),
        ] {
            assert!(matches!(check_install(&body(ns, name, v)), Err(Invalid(_))), "{ns} {name} {v}");
        }
    }

    #[test]
    fn descriptions_keep_their_own_limit() {
        let long = "word ".repeat(100);
        let detail = serde_json::json!({ "description": long, "displayName": long });
        assert_eq!(text(&detail, "description", MAX_DESCRIPTION).chars().count(), 299);
        assert_eq!(text(&detail, "displayName", 128).chars().count(), 128);
    }

    #[test]
    fn urls_are_built_on_the_fixed_origin() {
        let b = body("acme", "night", "1.0.0");
        assert_eq!(api(&["acme", "night", "1.0.0"]).as_str(), "https://open-vsx.org/api/acme/night/1.0.0");
        assert_eq!(
            file_url(&b, &["acme.night-1.0.0.vsix"]).as_str(),
            "https://open-vsx.org/api/acme/night/1.0.0/file/acme.night-1.0.0.vsix"
        );
    }

    #[test]
    fn only_the_two_hosts_over_https_pass() {
        for ok in ["https://open-vsx.org/api/x", "https://openvsx.eclipsecontent.org/a/b.vsix"] {
            assert!(allowed(&Url::parse(ok).unwrap()), "{ok}");
        }
        for bad in [
            "http://open-vsx.org/api/x",
            "https://open-vsx.org:8443/api/x",
            "https://user@open-vsx.org/api/x",
            "https://evil.example/x",
            "https://open-vsx.org.evil.example/x",
            "https://127.0.0.1/x",
        ] {
            assert!(!allowed(&Url::parse(bad).unwrap()), "{bad}");
        }
    }

    #[test]
    fn icons_come_only_from_the_extension_files_and_never_as_svg() {
        let b = body("acme", "night", "1.0.0");
        let detail = |icon: &str| serde_json::json!({"files": {"icon": icon}});
        assert_eq!(
            icon_path(&detail("https://open-vsx.org/api/acme/night/1.0.0/file/images/icon.png"), &b),
            Some(vec!["images".to_string(), "icon.png".to_string()])
        );
        for bad in [
            "https://open-vsx.org/api/acme/night/1.0.0/file/icon.svg",
            "https://open-vsx.org/api/other/night/1.0.0/file/icon.png",
            "https://evil.example/api/acme/night/1.0.0/file/icon.png",
            "https://open-vsx.org/api/acme/night/1.0.0/file/../../../x.png",
            "https://open-vsx.org/api/acme/night/1.0.0/file/icon.png?x=1",
        ] {
            assert_eq!(icon_path(&detail(bad), &b), None, "{bad}");
        }
        assert_eq!(sniff(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
    }

    #[test]
    fn queries_are_bounded() {
        assert_eq!(check_query("  dracula ", 0).unwrap(), "dracula");
        assert!(check_query(&"x".repeat(101), 0).is_err());
        assert!(check_query("a\nb", 0).is_err());
        assert!(check_query("a", 1_001).is_err());
    }
}
