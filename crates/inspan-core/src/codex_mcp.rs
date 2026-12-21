use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, value};

use crate::steps::{LEGACY_MCP_NAME, MCP_NAME};

const SERVERS: &str = "mcp_servers";
pub const REQUIRE_THREAD: &str = "INSPAN_REQUIRE_T3_THREAD";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexState {
    Current,
    Stale,
    Problem,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexTarget {
    pub path: PathBuf,
    pub status: CodexState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

pub fn config_path(codex: &Path) -> PathBuf {
    codex.join("config.toml")
}

fn edit(text: &str, bin: &Path, remove: bool) -> Result<Option<String>> {
    let mut doc = text.parse::<DocumentMut>().map_err(|_| anyhow::anyhow!("invalid TOML, left unchanged"))?;
    if !doc.contains_key(SERVERS) {
        if remove {
            return Ok(None);
        }
        let mut table = Table::new();
        table.set_implicit(true);
        doc.insert(SERVERS, Item::Table(table));
    }
    let servers = doc[SERVERS].as_table_like_mut().context("mcp_servers must be a table")?;
    let command = bin.to_str().context("Inspan path is not UTF-8")?;
    if remove {
        let Some(entry) = servers.get(MCP_NAME) else { return Ok(None) };
        if entry.get("command").and_then(Item::as_str) != Some(command)
            || !stdio_args(entry)
            || entry.get("env").and_then(|e| e.get(REQUIRE_THREAD)).and_then(Item::as_str) != Some("1")
        {
            return Ok(None);
        }
        servers.remove(MCP_NAME);
        return Ok(Some(doc.to_string()));
    }

    if servers.contains_key(MCP_NAME) && servers.contains_key(LEGACY_MCP_NAME) {
        bail!("both inspan and t3cm are configured, review the duplicate before migrating");
    }
    let legacy = servers.remove(LEGACY_MCP_NAME);
    let renamed = legacy.is_some();
    if !servers.contains_key(MCP_NAME) {
        servers.insert(MCP_NAME, legacy.unwrap_or_else(|| Item::Table(Table::new())));
    }
    let entry = servers.get_mut(MCP_NAME).context("missing inspan entry")?;
    let stdio = stdio_args(entry);
    let managed = entry.get("env").and_then(|e| e.get(REQUIRE_THREAD)).and_then(Item::as_str) == Some("1");
    let mut changed = renamed;
    let server = entry.as_table_like_mut().context("mcp_servers.inspan must be a table")?;
    if server.get("env").is_some_and(|env| env.get("T3CODE_THREAD_ID").is_some()) {
        bail!("remove the fixed T3CODE_THREAD_ID from the Inspan environment");
    }
    if let Some(url) = server.get("url") {
        if !matches!(url.as_str(), Some("http://127.0.0.1:47731/mcp" | "http://localhost:47731/mcp"))
            || server.contains_key("command")
            || ["bearer_token_env_var", "oauth", "auth"].iter().any(|key| server.contains_key(key))
        {
            bail!("custom Inspan HTTP configuration, left unchanged");
        }
        for name in ["http_headers", "env_http_headers"] {
            if let Some(headers) = server.get(name)
                && !headers.as_table_like().is_some_and(|t| {
                    t.iter().all(|(k, v)| {
                        name == "env_http_headers"
                            && matches!(
                                (k, v.as_str()),
                                ("X-T3-Thread", Some("T3CODE_THREAD_ID")) | ("X-T3-Config-Dir", Some("CODEX_HOME"))
                            )
                    })
                })
            {
                bail!("custom Inspan HTTP headers, left unchanged");
            }
            server.remove(name);
        }
        server.remove("url");
        changed = true;
    }
    if let Some(existing) = server.get("command") {
        let path = Path::new(existing.as_str().context("invalid Inspan command")?);
        match path.file_name().and_then(|n| n.to_str()) {
            Some("inspan" | "inspan.exe") if stdio && managed => {}
            Some("inspan" | "inspan.exe") if stdio => return Ok(renamed.then(|| doc.to_string())),
            Some("t3cm" | "t3cm.exe") if stdio || !server.contains_key("args") => {
                server.remove("command");
            }
            _ => bail!("custom Inspan command, left unchanged"),
        }
    }
    if server.contains_key("args") && !stdio {
        bail!("custom Inspan arguments, left unchanged");
    }
    if server.get("command").and_then(Item::as_str) != Some(command) {
        server.insert("command", value(command));
        changed = true;
    }
    if !stdio {
        server.insert("args", value(Array::from_iter(["stdio"])));
        changed = true;
    }
    let vars =
        server.entry("env_vars").or_insert(value(Array::new())).as_array_mut().context("invalid Inspan env_vars")?;
    let forwarded = |v: &toml_edit::Value, name: &str| {
        v.as_str() == Some(name)
            || v.as_inline_table().and_then(|t| t.get("name")).and_then(toml_edit::Value::as_str) == Some(name)
    };
    if vars.iter().any(|v| forwarded(v, "T3CODE_THREAD_ID")) {
        bail!("remove T3CODE_THREAD_ID from env_vars so T3 can supply it per thread");
    }
    for name in [
        "CODEX_HOME",
        "T3CODE_HOME",
        "INSPAN_CONFIG",
        "INSPAN_STATE_DIR",
        "INSPAN_T3_BIN",
        "INSPAN_T3_ORIGIN",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "T3WF_CONFIG",
        "CLAUDE_CONFIG_DIR",
        "GEMINI_HOME",
    ] {
        if !vars.iter().any(|v| forwarded(v, name)) {
            vars.push(name);
            changed = true;
        }
    }
    let env = server
        .entry("env")
        .or_insert(value(InlineTable::new()))
        .as_table_like_mut()
        .context("invalid Inspan environment")?;
    if !managed {
        env.insert(REQUIRE_THREAD, value("1"));
        changed = true;
    }
    Ok(changed.then(|| doc.to_string()))
}

fn stdio_args(entry: &Item) -> bool {
    entry
        .get("args")
        .and_then(Item::as_array)
        .is_some_and(|a| a.len() == 1 && a.get(0).and_then(toml_edit::Value::as_str) == Some("stdio"))
}

pub fn inspect(codex: &Path, bin: &Path) -> Option<CodexTarget> {
    if !codex.is_dir() {
        return None;
    }
    let path = config_path(codex);
    let result = crate::steps::read_optional_bytes(&path)
        .and_then(|raw| edit(std::str::from_utf8(raw.as_deref().unwrap_or_default())?, bin, false));
    let (status, problem) = match result {
        Ok(Some(_)) => (CodexState::Stale, None),
        Ok(None) => (CodexState::Current, None),
        Err(e) => (CodexState::Problem, Some(e.to_string())),
    };
    Some(CodexTarget { path, status, problem })
}

pub fn update(path: &Path, bin: &Path, remove: bool) -> Result<bool> {
    if remove && !path.try_exists()? {
        return Ok(false);
    }
    crate::steps::edit_locked(path, false, |raw| {
        Ok(edit(std::str::from_utf8(raw.unwrap_or_default())?, bin, remove)?.map(String::into_bytes))
    })
}
