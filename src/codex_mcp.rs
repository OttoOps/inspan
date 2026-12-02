use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;

use crate::steps::{LEGACY_MCP_NAME, MCP_NAME};

const SERVERS: &str = "mcp_servers";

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

fn key_segments(text: &str) -> Option<Vec<String>> {
    let mut segs = Vec::new();
    let mut chars = text.trim().chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let seg = match chars.peek()? {
            q @ ('"' | '\'') => {
                let q = *q;
                chars.next();
                let mut s = String::new();
                loop {
                    match chars.next()? {
                        c if c == q => break,
                        '\\' if q == '"' => s.push(chars.next()?),
                        c => s.push(c),
                    }
                }
                s
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        s.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if s.is_empty() {
                    return None;
                }
                s
            }
        };
        segs.push(seg);
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        match chars.next() {
            None => return Some(segs),
            Some('.') => {}
            Some(_) => return None,
        }
    }
}

struct Header {
    segs: Vec<String>,
    tail: String,
}

fn header(line: &str) -> Option<Header> {
    let t = line.trim_start();
    if !t.starts_with('[') || t.starts_with("[[") {
        return None;
    }
    let inner = &t[1..];
    let mut quote = None;
    for (i, c) in inner.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, ']') => {
                return Some(Header { segs: key_segments(&inner[..i])?, tail: inner[i + 1..].to_string() });
            }
            _ => {}
        }
    }
    None
}

fn is_table_line(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

fn under(segs: &[String], name: &str) -> bool {
    segs.len() >= 2 && segs[0] == SERVERS && segs[1] == name
}

fn bare(seg: &str) -> bool {
    !seg.is_empty() && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn render(segs: &[String]) -> String {
    segs.iter().map(|s| if bare(s) { s.clone() } else { format!("{s:?}") }).collect::<Vec<_>>().join(".")
}

#[derive(Clone, Copy, PartialEq)]
enum Lex {
    Code,
    Basic,
    Literal,
    MultiBasic,
    MultiLiteral,
}

fn code_lines(text: &str) -> Vec<(&str, bool)> {
    let mut state = Lex::Code;
    let mut out = Vec::new();
    for line in text.split_inclusive('\n') {
        out.push((line, state == Lex::Code));
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let triple = |q: u8| b[i..].starts_with(&[q, q, q]);
            let run = |q: u8| b[i..].iter().take_while(|&&c| c == q).count().min(5);
            match (state, b[i]) {
                (Lex::Code, b'#') => break,
                (Lex::Code, b'"') if triple(b'"') => (state, i) = (Lex::MultiBasic, i + 2),
                (Lex::Code, b'"') => state = Lex::Basic,
                (Lex::Code, b'\'') if triple(b'\'') => (state, i) = (Lex::MultiLiteral, i + 2),
                (Lex::Code, b'\'') => state = Lex::Literal,
                (Lex::Basic | Lex::MultiBasic, b'\\') => i += 1,
                (Lex::Basic, b'"') | (Lex::Literal, b'\'') => state = Lex::Code,
                (Lex::MultiBasic, b'"') if triple(b'"') => (state, i) = (Lex::Code, i + run(b'"') - 1),
                (Lex::MultiLiteral, b'\'') if triple(b'\'') => (state, i) = (Lex::Code, i + run(b'\'') - 1),
                _ => {}
            }
            i += 1;
        }
        if matches!(state, Lex::Basic | Lex::Literal) {
            state = Lex::Code;
        }
    }
    out
}

struct Scan {
    legacy: bool,
    current: bool,
    inline: Option<usize>,
}

fn scan(text: &str) -> Scan {
    let mut out = Scan { legacy: false, current: false, inline: None };
    let mut table: Vec<String> = Vec::new();
    for (n, (line, code)) in code_lines(text).into_iter().enumerate() {
        if !code {
            continue;
        }
        if let Some(h) = header(line) {
            out.legacy |= under(&h.segs, LEGACY_MCP_NAME);
            out.current |= under(&h.segs, MCP_NAME);
            table = h.segs;
            continue;
        }
        if is_table_line(line) {
            table.clear();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let Some(segs) = key_segments(key) else { continue };
        let full: Vec<String> = table.iter().cloned().chain(segs).collect();
        if full == [SERVERS] && value.contains(LEGACY_MCP_NAME) {
            out.inline.get_or_insert(n + 1);
        }
        if under(&full, LEGACY_MCP_NAME) && !under(&table, LEGACY_MCP_NAME) {
            out.inline.get_or_insert(n + 1);
        }
        if under(&full, MCP_NAME) && !under(&table, MCP_NAME) {
            out.current = true;
        }
    }
    out
}

pub fn inspect(codex: &Path) -> Option<CodexTarget> {
    let path = config_path(codex);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            return Some(CodexTarget { path, status: CodexState::Problem, problem: Some(format!("cannot read: {e}")) });
        }
    };
    let s = scan(&text);
    if let Some(line) = s.inline {
        return Some(CodexTarget {
            path,
            status: CodexState::Problem,
            problem: Some(format!(
                "line {line} defines {SERVERS}.{LEGACY_MCP_NAME} inline; rename it to {SERVERS}.{MCP_NAME} by hand"
            )),
        });
    }
    let status = if s.legacy { CodexState::Stale } else { CodexState::Current };
    Some(CodexTarget { path, status, problem: None })
}

pub fn renamed(text: &str) -> Option<String> {
    let s = scan(text);
    if !s.legacy || s.inline.is_some() {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut dropping = false;
    for (line, code) in code_lines(text) {
        if let Some(mut h) = header(line).filter(|_| code) {
            dropping = false;
            if under(&h.segs, LEGACY_MCP_NAME) {
                if s.current {
                    dropping = true;
                    continue;
                }
                h.segs[1] = MCP_NAME.to_string();
                let indent = &line[..line.len() - line.trim_start().len()];
                out.push_str(&format!("{indent}[{}]{}", render(&h.segs), h.tail));
                continue;
            }
        } else if code && is_table_line(line) {
            dropping = false;
        }
        if !dropping {
            out.push_str(line);
        }
    }
    Some(out)
}

pub fn rename(path: &Path) -> Result<bool> {
    crate::steps::edit_locked(path, false, |raw| {
        let Some(raw) = raw else { return Ok(None) };
        let text = std::str::from_utf8(raw).map_err(|e| anyhow::anyhow!("{} is not UTF-8: {e}", path.display()))?;
        Ok(renamed(text).map(String::into_bytes))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_the_legacy_table_and_its_subtables() {
        let text = "model = \"x\"\n\n[mcp_servers.t3cm]\nurl = \"http://127.0.0.1:47731/mcp\"\n\n[mcp_servers.t3cm.env_http_headers]\nX-T3-Thread = \"T3CODE_THREAD_ID\"\n\n[mcp_servers.other]\ncommand = \"o\"\n";
        let want = "model = \"x\"\n\n[mcp_servers.inspan]\nurl = \"http://127.0.0.1:47731/mcp\"\n\n[mcp_servers.inspan.env_http_headers]\nX-T3-Thread = \"T3CODE_THREAD_ID\"\n\n[mcp_servers.other]\ncommand = \"o\"\n";
        assert_eq!(renamed(text).as_deref(), Some(want));
        assert_eq!(renamed(want), None);
    }

    #[test]
    fn quoted_keys_and_trailing_comments_survive() {
        let text = "[ mcp_servers . \"t3cm\" ] # mine\ncommand = \"t3cm\"\n";
        assert_eq!(renamed(text).as_deref(), Some("[mcp_servers.inspan] # mine\ncommand = \"t3cm\"\n"));
    }

    #[test]
    fn drops_the_legacy_table_when_inspan_is_already_there() {
        let text = "[mcp_servers.inspan]\nurl = \"a\"\n\n[mcp_servers.t3cm]\nurl = \"b\"\n[mcp_servers.t3cm.tools]\nx = 1\n[profile]\ny = 2\n";
        assert_eq!(renamed(text).as_deref(), Some("[mcp_servers.inspan]\nurl = \"a\"\n\n[profile]\ny = 2\n"));
    }

    #[test]
    fn an_inline_legacy_entry_is_left_for_a_person() {
        for text in ["[mcp_servers]\nt3cm = { url = \"a\" }\n", "mcp_servers.t3cm.url = \"a\"\n"] {
            assert_eq!(renamed(text), None, "{text}");
            assert!(scan(text).inline.is_some(), "{text}");
        }
        assert_eq!(renamed("[mcp_servers.t3cmx]\nurl = \"a\"\n"), None);
        assert!(scan("mcp_servers = { t3cm = { url = \"a\" } }\n").inline.is_some());
    }

    #[test]
    fn headers_inside_multiline_strings_are_text() {
        let text = "developer_instructions = \"\"\"\n[mcp_servers.inspan]\nnot a table\n\"\"\"\n\n[mcp_servers.t3cm]\nurl = \"a\"\n";
        let want = "developer_instructions = \"\"\"\n[mcp_servers.inspan]\nnot a table\n\"\"\"\n\n[mcp_servers.inspan]\nurl = \"a\"\n";
        assert_eq!(renamed(text).as_deref(), Some(want));
        let text = "[mcp_servers.t3cm]\nnote = '''\n[mcp_servers.t3cm.x]\n'''\n";
        assert_eq!(renamed(text).as_deref(), Some("[mcp_servers.inspan]\nnote = '''\n[mcp_servers.t3cm.x]\n'''\n"));
        let text = "[mcp_servers.inspan]\nurl = \"a\"\n[mcp_servers.t3cm]\nurl = \"b\" # \"\"\"\nx = \"\\\"\"\"\"\n[profiles.review]\nmodel = \"m\"\n";
        assert_eq!(
            renamed(text).as_deref(),
            Some("[mcp_servers.inspan]\nurl = \"a\"\n[profiles.review]\nmodel = \"m\"\n"),
            "a quote run in a comment or an escaped quote opens no string"
        );
        let text = "[mcp_servers.inspan]\n[mcp_servers.t3cm]\nnote = \"\"\"\nsaid \"hi\"\"\"\" # \"\"\"\"\n[profiles.review]\nmodel = \"m\"\n";
        assert_eq!(
            renamed(text).as_deref(),
            Some("[mcp_servers.inspan]\n[profiles.review]\nmodel = \"m\"\n"),
            "a closing quote run is consumed whole"
        );
    }
}
