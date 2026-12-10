use std::borrow::Cow;

use serde_json::Value;

pub struct Decoded {
    pub value: Value,
    pub lone_surrogates: Vec<String>,
}

pub fn from_slice(raw: &[u8], watch: impl Fn(&str) -> bool) -> serde_json::Result<Decoded> {
    let err = match serde_json::from_slice(raw) {
        Ok(value) => return Ok(Decoded { value, lone_surrogates: Vec::new() }),
        Err(e) => e,
    };
    let Ok(text) = std::str::from_utf8(raw) else { return Err(err) };
    let (fixed, lone_surrogates) = replace_lone_surrogates(text, watch);
    if fixed == text {
        return Err(err);
    }
    Ok(Decoded { value: serde_json::from_str(&fixed)?, lone_surrogates })
}

enum Frame {
    Object { base: usize, keyed: bool },
    Array { base: usize, index: usize },
}

fn under(pointer: &str, path: &str) -> bool {
    pointer.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn replace_lone_surrogates(text: &str, watch: impl Fn(&str) -> bool) -> (String, Vec<String>) {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut stack = Vec::new();
    let mut path = String::new();
    let mut lone: Vec<String> = Vec::new();
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'{' => stack.push(Frame::Object { base: path.len(), keyed: false }),
            b'[' => {
                stack.push(Frame::Array { base: path.len(), index: 0 });
                path.push_str("/0");
            }
            b'}' | b']' => {
                if let Some(Frame::Object { base, .. } | Frame::Array { base, .. }) = stack.pop() {
                    path.truncate(base);
                }
            }
            b',' => match stack.last_mut() {
                Some(Frame::Object { base, keyed }) => {
                    path.truncate(*base);
                    *keyed = false;
                }
                Some(Frame::Array { base, index }) => {
                    *index += 1;
                    path.truncate(*base);
                    path.push_str(&format!("/{index}"));
                }
                None => {}
            },
            b'"' => {
                let end = string_end(b, i);
                let (fixed, replaced) = fix_string(&text[i..end]);
                match stack.last_mut() {
                    Some(Frame::Object { keyed: keyed @ false, .. }) => {
                        *keyed = true;
                        let key: String = serde_json::from_str(&fixed).unwrap_or_default();
                        path.push('/');
                        path.push_str(&key.replace('~', "~0").replace('/', "~1"));
                        lone.retain(|p| !under(p, &path));
                    }
                    _ if replaced && watch(&path) => lone.push(path.clone()),
                    _ => {}
                }
                out.push_str(&text[copied..i]);
                out.push_str(&fixed);
                (i, copied) = (end, end);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push_str(&text[copied..]);
    (out, lone)
}

fn string_end(b: &[u8], start: usize) -> usize {
    let mut j = start + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return j + 1,
            _ => j += 1,
        }
    }
    b.len()
}

fn code_unit(s: &str, at: usize) -> Option<u16> {
    let hex = s.get(at..at + 6)?.strip_prefix("\\u")?;
    hex.bytes().all(|c| c.is_ascii_hexdigit()).then_some(())?;
    u16::from_str_radix(hex, 16).ok()
}

fn fix_string(s: &str) -> (Cow<'_, str>, bool) {
    let b = s.as_bytes();
    let mut out = String::new();
    let (mut j, mut copied) = (0, 0);
    while j < b.len() {
        if b[j] != b'\\' {
            j += 1;
            continue;
        }
        match code_unit(s, j) {
            Some(0xd800..=0xdbff) if code_unit(s, j + 6).is_some_and(|lo| (0xdc00..=0xdfff).contains(&lo)) => j += 12,
            Some(0xd800..=0xdfff) => {
                out.push_str(&s[copied..j]);
                out.push_str("\\ufffd");
                j += 6;
                copied = j;
            }
            _ => j += 2,
        }
    }
    if copied == 0 {
        return (Cow::Borrowed(s), false);
    }
    out.push_str(&s[copied..]);
    (Cow::Owned(out), true)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn lone(raw: &str) -> (Value, Vec<String>) {
        let d = from_slice(raw.as_bytes(), |_| true).unwrap();
        (d.value, d.lone_surrogates)
    }

    #[test]
    fn well_formed_json_decodes_as_serde_json_does() {
        let raw = r#"{"name": "😀 \\ud800", "n": [1, "A"]}"#;
        assert_eq!(lone(raw), (serde_json::from_str(raw).unwrap(), vec![]));
    }

    #[test]
    fn lone_surrogates_become_replacement_characters_at_their_paths() {
        let raw = r#"{"name": "a\ud800b", "source": {"kind": "ai", "label": "\udc00"}, "x/y": ["ok", "\ud83d"], "k\udfff": {"v": "\ud800𐈀"}}"#;
        let (value, at) = lone(raw);
        assert_eq!(
            value,
            json!({"name": "a\u{fffd}b", "source": {"kind": "ai", "label": "\u{fffd}"}, "x/y": ["ok", "\u{fffd}"], "k\u{fffd}": {"v": "\u{fffd}\u{10200}"}})
        );
        assert_eq!(at, ["/name", "/source/label", "/x~1y/1", "/k\u{fffd}/v"]);
        assert_eq!(lone(r#"{"\ud800": "x"}"#), (json!({"\u{fffd}": "x"}), vec![]));
    }

    #[test]
    fn only_watched_paths_are_recorded() {
        let raw = br#"{"name": "\ud800", "pad": [["\ud800"], {"name": "\ud800"}]}"#;
        let d = from_slice(raw, |p| p == "/name").unwrap();
        assert_eq!(d.lone_surrogates, ["/name"]);
    }

    #[test]
    fn a_repeated_member_drops_the_marks_of_the_value_it_replaces() {
        let (value, at) =
            lone(r#"{"name": "\ud800", "source": {"label": "\udc00"}, "name": "ok", "source": {"kind": "ai"}}"#);
        assert_eq!((value, at), (json!({"name": "ok", "source": {"kind": "ai"}}), vec![]));
        let (_, at) = lone(r#"{"name": "ok", "name": "\ud800"}"#);
        assert_eq!(at, ["/name"]);
    }

    #[test]
    fn other_malformed_bodies_keep_their_own_error() {
        assert!(from_slice(b"{\"version\": 1,", |_| true).is_err());
        assert!(from_slice(br#"{"name": "\ud800", }"#, |_| true).is_err());
        assert!(from_slice(b"{\"name\": \"\xed\xa0\x80\"}", |_| true).is_err());
    }
}
