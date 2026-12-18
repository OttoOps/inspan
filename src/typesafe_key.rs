use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config_edit::{Document, Edit};
use crate::platform::home_dir;
use crate::typesafe::{self, Ask, KEY_RULE, Question, TypesafeError};
use crate::upstream::Reference;
use crate::upstream::config::{expand_tilde, sole_reference};
use crate::wf::Wf;

pub const SECRETS_DIR: &str = "secrets";
pub const KEY_FILE: &str = "typesafe-api-key";
pub const MAX_KEY_BYTES: usize = 4096;
const READ_BUDGET: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum KeyState {
    NotSet,
    Set,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum KeySource {
    Managed,
    File,
    Env,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TypesafeKeyStatus {
    pub state: KeyState,
    pub source: Option<KeySource>,
    pub editable: bool,
    pub enabled: bool,
    pub problem: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct TypesafeKeyBody {
    pub key: String,
}

impl std::fmt::Debug for TypesafeKeyBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypesafeKeyBody").field("key", &crate::upstream::REDACTED).finish()
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TypesafeKeyTest {
    pub ok: bool,
    pub code: Option<String>,
    pub message: String,
    pub model: Option<String>,
    pub latency_ms: u64,
}

#[derive(Debug)]
pub enum KeyRefused {
    External(KeySource),
    NotAReference,
    Unmanageable,
    BadKey(&'static str),
}

impl KeyRefused {
    pub fn is_conflict(&self) -> bool {
        !matches!(self, KeyRefused::BadKey(_))
    }
}

impl std::fmt::Display for KeyRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let edit = "change typesafe.apiKey in the config file to replace or remove it";
        match self {
            KeyRefused::External(KeySource::Env) => {
                write!(f, "typesafe.apiKey reads the key from an environment variable, which inspan does not manage; {edit}")
            }
            KeyRefused::External(_) => {
                write!(f, "typesafe.apiKey reads the key from a file inspan does not manage; {edit}")
            }
            KeyRefused::NotAReference => {
                write!(f, "typesafe.apiKey {KEY_RULE}; fix it in the config file first")
            }
            KeyRefused::Unmanageable => f.write_str(
                "the config directory's path can't be written as a ${file:...} reference; set typesafe.apiKey in the config file",
            ),
            KeyRefused::BadKey(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for KeyRefused {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Current {
    Absent,
    Managed,
    External(KeySource),
    Invalid,
}

impl Wf {
    pub fn managed_key_path(&self) -> PathBuf {
        let config = self.config_path();
        let config = std::path::absolute(&config).unwrap_or(config);
        config.parent().unwrap_or(Path::new(".")).join(SECRETS_DIR).join(KEY_FILE)
    }

    pub async fn typesafe_key_status(&self) -> Result<TypesafeKeyStatus> {
        let file = {
            let _g = self.config_lock.lock().await;
            Document::read(&self.config_path())?
        };
        Ok(self.key_status(&file.value()?).await)
    }

    pub async fn set_typesafe_key(&self, body: TypesafeKeyBody) -> Result<TypesafeKeyStatus> {
        let key = check_key(&body.key)?;
        let managed = self.managed_key_path();
        let path = self.config_path();
        let after = {
            let _g = self.config_lock.lock().await;
            refuse(self.current(&Document::read(&path)?.value()?))?;
            let _keys = lock_keys(&managed).await?;
            let pub_g = self.config_publish_lock.lock().await;
            let _dispatch = self.store.lock_activity_settings().await?;
            let file = Document::read(&path)?;
            let value = file.value()?;
            match self.current(&value) {
                Current::External(source) => return Err(KeyRefused::External(source).into()),
                Current::Invalid => return Err(KeyRefused::NotAReference.into()),
                Current::Managed => {
                    let saved = file.config()?;
                    write_key(&managed, key)?;
                    self.use_typesafe(&pub_g, saved.typesafe);
                }
                Current::Absent => {
                    let reference = reference_for(&managed).ok_or(KeyRefused::Unmanageable)?;
                    let draft = file.edit(&[Edit::Set { path: api_key_path(), value: json!(reference) }])?;
                    let section = draft.config().typesafe.clone();
                    let aside = set_aside(&managed)?;
                    let saved = write_key(&managed, key).and_then(|()| draft.save().map(drop));
                    if let Err(e) = saved {
                        if self.names_managed(&path) {
                            discard(aside.as_deref());
                        } else {
                            put_back(&managed, aside.as_deref());
                        }
                        return Err(e);
                    }
                    self.use_typesafe(&pub_g, section);
                    discard(aside.as_deref());
                }
            }
            Document::read(&path)?.value()?
        };
        Ok(self.key_status(&after).await)
    }

    /// Clears the reference first, so a failed save leaves the key in use. A file left behind shows in the status.
    pub async fn remove_typesafe_key(&self) -> Result<TypesafeKeyStatus> {
        let managed = self.managed_key_path();
        let path = self.config_path();
        let after = {
            let _g = self.config_lock.lock().await;
            refuse(self.current(&Document::read(&path)?.value()?))?;
            let _keys = lock_keys(&managed).await?;
            let pub_g = self.config_publish_lock.lock().await;
            let _dispatch = self.store.lock_activity_settings().await?;
            let file = Document::read(&path)?;
            let value = file.value()?;
            match self.current(&value) {
                Current::External(source) => return Err(KeyRefused::External(source).into()),
                Current::Invalid => return Err(KeyRefused::NotAReference.into()),
                Current::Absent => remove_key(&managed)?,
                Current::Managed => {
                    key_entry(&managed)?;
                    let draft = file.edit(&[Edit::Unset { path: api_key_path() }])?;
                    let section = draft.config().typesafe.clone();
                    draft.save()?;
                    self.use_typesafe(&pub_g, section);
                    remove_key(&managed).context(
                        "typesafe.apiKey no longer names the key file, but it is still on disk; Remove key deletes it",
                    )?;
                }
            }
            Document::read(&path)?.value()?
        };
        Ok(self.key_status(&after).await)
    }

    pub async fn test_typesafe_key(&self) -> TypesafeKeyTest {
        let started = Instant::now();
        let answered = self.typesafe_ask(key_test()).await;
        let latency_ms = started.elapsed().as_millis() as u64;
        match answered {
            Ok(answer) => TypesafeKeyTest {
                ok: true,
                code: None,
                message: "TypeSafe accepted the key and answered".into(),
                model: Some(answer.model),
                latency_ms,
            },
            Err(e) => TypesafeKeyTest {
                ok: false,
                code: Some(e.code().into()),
                message: match e {
                    TypesafeError::BadResponse { .. } => "TypeSafe's answer did not match the test question".into(),
                    e => e.to_string(),
                },
                model: None,
                latency_ms,
            },
        }
    }

    fn current(&self, file: &Value) -> Current {
        match &file["typesafe"]["apiKey"] {
            Value::Null => Current::Absent,
            Value::String(raw) => match sole_reference(raw) {
                Some(Reference::Env(_)) => Current::External(KeySource::Env),
                Some(Reference::File(p)) if expand_tilde(&p.to_string_lossy()) == self.managed_key_path() => {
                    Current::Managed
                }
                Some(Reference::File(_)) => Current::External(KeySource::File),
                _ => Current::Invalid,
            },
            _ => Current::Invalid,
        }
    }

    async fn key_status(&self, file: &Value) -> TypesafeKeyStatus {
        let current = self.current(file);
        let (source, editable) = match current {
            Current::Absent => match key_entry(&self.managed_key_path()) {
                Ok(true) => (Some(KeySource::Managed), true),
                Ok(false) => (None, true),
                Err(_) => (None, false),
            },
            Current::Managed => (Some(KeySource::Managed), key_entry(&self.managed_key_path()).is_ok()),
            Current::External(source) => (Some(source), false),
            Current::Invalid => (None, false),
        };
        let (state, problem) = match (current, file["typesafe"]["apiKey"].as_str()) {
            (Current::Absent, _) => (KeyState::NotSet, None),
            (Current::Invalid, _) | (_, None) => (KeyState::Unreadable, Some(format!("typesafe.apiKey {KEY_RULE}"))),
            (_, Some(raw)) => match readable(raw.to_string()).await {
                Ok(()) => (KeyState::Set, None),
                Err(why) => (KeyState::Unreadable, Some(why)),
            },
        };
        TypesafeKeyStatus { state, source, editable, enabled: self.config().typesafe.enabled, problem }
    }

    fn names_managed(&self, path: &Path) -> bool {
        Document::read(path).ok().and_then(|d| d.value().ok()).is_some_and(|v| self.current(&v) == Current::Managed)
    }

    fn use_typesafe(&self, pub_g: &tokio::sync::MutexGuard<'_, ()>, section: typesafe::TypesafeConfig) {
        let prev = self.config();
        if prev.typesafe == section {
            self.refresh_activity(crate::decide::DecisionProvider::Typesafe);
            return;
        }
        let mut next = (*prev).clone();
        next.typesafe = section;
        self.publish_config_locked(pub_g, Arc::new(next));
        self.changed();
    }
}

fn refuse(current: Current) -> Result<(), KeyRefused> {
    match current {
        Current::External(source) => Err(KeyRefused::External(source)),
        Current::Invalid => Err(KeyRefused::NotAReference),
        Current::Absent | Current::Managed => Ok(()),
    }
}

fn api_key_path() -> Vec<String> {
    vec!["typesafe".into(), "apiKey".into()]
}

fn check_key(raw: &str) -> Result<&str, KeyRefused> {
    let key = raw.trim();
    if key.is_empty() {
        return Err(KeyRefused::BadKey("enter the API key"));
    }
    if key.len() > MAX_KEY_BYTES {
        return Err(KeyRefused::BadKey("the API key is longer than 4096 bytes"));
    }
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(KeyRefused::BadKey(
            "the API key holds a character an HTTP header cannot carry, such as a space or a line break",
        ));
    }
    Ok(key)
}

fn key_test() -> Ask {
    let question = Question::Noul { instructions: Some(json!("Is this a connection test?")), criteria: None };
    Ask {
        state: json!("inspan checks that its TypeSafe API key works."),
        questions: [("test".to_string(), question)].into(),
        ..Ask::default()
    }
}

async fn readable(raw: String) -> Result<(), String> {
    let read = tokio::task::spawn_blocking(move || typesafe::read_key(Some(&raw)).map(drop));
    match tokio::time::timeout(READ_BUDGET, read).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(TypesafeError::NoKey { reason }))) => Err(reason),
        Ok(Ok(Err(other))) => Err(other.to_string()),
        Ok(Err(_)) => Err("the key could not be read".into()),
        Err(_) => Err("reading the key took longer than 5 seconds".into()),
    }
}

/// The reference is written with `~/` under the home directory, so a shared config doesn't show the user's name.
fn reference_for(path: &Path) -> Option<String> {
    let under_home = home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf));
    let shown = match under_home.filter(|rel| !rel.as_os_str().is_empty()) {
        Some(rel) if cfg!(windows) => format!("~/{}", rel.to_str()?.replace('\\', "/")),
        Some(rel) => format!("~/{}", rel.to_str()?),
        None => path.to_str()?.to_string(),
    };
    let reference = format!("${{file:{shown}}}");
    match sole_reference(&reference) {
        Some(Reference::File(p)) if expand_tilde(&p.to_string_lossy()) == path => Some(reference),
        _ => None,
    }
}

fn key_dir(path: &Path) -> std::io::Result<&Path> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("the key file has no directory"))?;
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::other(format!(
            "{} is a link; inspan keeps the key only in a real folder",
            dir.display()
        ))),
        _ => Ok(dir),
    }
}

fn key_entry(path: &Path) -> std::io::Result<bool> {
    key_dir(path)?;
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() || meta.file_type().is_symlink() => Ok(true),
        Ok(_) => Err(std::io::Error::other(format!("{} is not a file or a link", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Held from the config read to the last file change, so a second inspan on the same config waits its turn.
async fn lock_keys(managed: &Path) -> Result<std::fs::File> {
    let managed = managed.to_path_buf();
    let locked = tokio::task::spawn_blocking(move || {
        let mut folder = std::fs::DirBuilder::new();
        folder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(key_dir(&managed)?)?;
        crate::steps::lock_beside(&managed)
    });
    locked.await.context("locking the TypeSafe key")?.context("locking the TypeSafe key")
}

fn hidden(dir: &Path, what: &str) -> std::io::Result<PathBuf> {
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(std::io::Error::other)?;
    Ok(dir.join(format!(".{KEY_FILE}.{what}.{}.{}", std::process::id(), u64::from_le_bytes(nonce))))
}

/// Renames a file or link at the key's path out of the way, so a failed save can put it back.
fn set_aside(path: &Path) -> Result<Option<PathBuf>> {
    if !key_entry(path)? {
        return Ok(None);
    }
    let aside = hidden(key_dir(path)?, "old")?;
    std::fs::rename(path, &aside).with_context(|| format!("moving the key file {} aside", path.display()))?;
    Ok(Some(aside))
}

fn put_back(path: &Path, aside: Option<&Path>) {
    let undone = match aside {
        Some(aside) => std::fs::rename(aside, path),
        None => remove_file(path),
    };
    if let Err(e) = undone {
        tracing::warn!(error = %e.kind(), "could not put back the TypeSafe key file after a failed save");
    }
}

fn discard(aside: Option<&Path>) {
    if let Some(Err(e)) = aside.map(remove_file) {
        tracing::warn!(error = %e.kind(), "could not delete the old TypeSafe key file");
    }
}

fn write_key(path: &Path, key: &str) -> Result<()> {
    write_private(path, format!("{key}\n").as_bytes())
        .with_context(|| format!("saving the key file {}", path.display()))
}

fn remove_key(path: &Path) -> Result<()> {
    key_entry(path).and_then(|_| remove_file(path)).with_context(|| format!("deleting the key file {}", path.display()))
}

fn remove_file(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A fresh 0600 file, synced, then renamed over the old one inside a 0700 directory, so a reader sees the
/// old key or the new one and never part of either. A link at the path is replaced, never followed.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = key_dir(path)?;
    std::fs::create_dir_all(dir)?;
    crate::platform::private_dir(dir)?;
    let tmp = hidden(dir, "new")?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return done;
    }
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_trimmed_and_must_fit_a_header() {
        assert_eq!(check_key("  tsk-abc \n").unwrap(), "tsk-abc");
        for bad in ["", "  \n", "tsk abc", "tsk-\u{e9}", "tsk\tabc"] {
            assert!(check_key(bad).is_err(), "{bad:?}");
        }
        assert!(check_key(&"k".repeat(MAX_KEY_BYTES)).is_ok());
        assert!(check_key(&"k".repeat(MAX_KEY_BYTES + 1)).is_err());
    }

    #[test]
    fn a_refusal_never_holds_the_key() {
        let marker = "tsk-SYNTHETIC-MARKER-1216";
        let body: TypesafeKeyBody = serde_json::from_value(json!({ "key": marker })).unwrap();
        assert!(!format!("{body:?}").contains(marker));
        let refused = check_key(&format!("{marker} {marker}")).unwrap_err();
        assert!(!format!("{refused} {refused:?}").contains(marker));
    }

    #[test]
    fn the_reference_round_trips_to_the_managed_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SECRETS_DIR).join(KEY_FILE);
        let reference = reference_for(&path).unwrap();
        let Some(Reference::File(p)) = sole_reference(&reference) else { panic!("{reference}") };
        assert_eq!(expand_tilde(&p.to_string_lossy()), path);
        assert_eq!(reference_for(&dir.path().join("a}b")), None, "a path that can't be a reference is refused");
        if let Some(home) = home_dir() {
            let under = reference_for(&home.join(".config/inspan/secrets/typesafe-api-key")).unwrap();
            assert_eq!(under, "${file:~/.config/inspan/secrets/typesafe-api-key}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_key_file_is_private_and_replaced_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SECRETS_DIR).join(KEY_FILE);
        write_key(&path, "first").unwrap();
        write_key(&path, "second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second\n");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        let left: Vec<_> =
            std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [KEY_FILE], "no temp file is left behind");
    }
}
