use crate::markdown::{self, clip};

pub const SUMMARY_CHARS: usize = 120;
pub const EXCERPT_CHARS: usize = 240;

const BLOCKS: &[&str] = &["details", "picture"];
const INLINE: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "div",
    "em",
    "hr",
    "i",
    "img",
    "kbd",
    "p",
    "source",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
];

pub fn clean(body: &str) -> String {
    let mut text = strip_comments(body);
    for tag in BLOCKS {
        text = strip_block(&text, tag);
    }
    text = strip_inline(&text);
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        out.push_str(line);
        blank = 0;
    }
    out
}

pub fn summary(clean: &str) -> String {
    let heading = clean.lines().map(|l| l.trim_start_matches(['#', '>', '-', ' '])).find_map(|l| {
        let (bold, rest) = l.strip_prefix("**")?.split_once("**")?;
        Some(bold.trim()).filter(|b| !b.is_empty() && rest.trim().is_empty())
    });
    let sentence = || {
        let paragraph = clean.split("\n\n").map(|p| p.lines().map(plain).collect::<Vec<_>>().join(" "));
        let first = paragraph.map(|p| p.trim().to_string()).find(|p| !p.is_empty()).unwrap_or_default();
        markdown::find(&first, &[". ", "? ", "! "]).map_or(first.clone(), |i| first[..=i].to_string())
    };
    clip(&heading.map_or_else(sentence, String::from), SUMMARY_CHARS)
}

fn plain(line: &str) -> String {
    let mut line = line.trim_start_matches(['#', '>', '-', ' ']);
    while let Some(rest) = line.strip_prefix("* ") {
        line = rest.trim_start_matches(['#', '>', '-', ' ']);
    }
    if line.trim_matches('*').is_empty() { String::new() } else { markdown::unbold(line).trim().to_string() }
}

fn strip_comments(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = match rest[start + 4..].find("-->") {
            Some(end) => &rest[start + 4 + end + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn tag_at(lower: &str, from: usize, prefix: &str) -> Option<usize> {
    let mut at = from;
    while let Some(i) = lower[at..].find(prefix) {
        let start = at + i;
        let next = lower[start + prefix.len()..].chars().next();
        if next.is_none_or(|c| c == '>' || c == '/' || c.is_whitespace()) {
            return Some(start);
        }
        at = start + prefix.len();
    }
    None
}

fn tag_end(s: &str, from: usize) -> usize {
    s[from..].find('>').map_or(s.len(), |i| from + i + 1)
}

fn strip_block(s: &str, tag: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let (open, close) = (format!("<{tag}"), format!("</{tag}"));
    let mut out = String::new();
    let mut i = 0;
    while let Some(start) = tag_at(&lower, i, &open) {
        out.push_str(&s[i..start]);
        let mut depth = 0usize;
        let mut j = start;
        i = loop {
            match (tag_at(&lower, j, &open), tag_at(&lower, j, &close)) {
                (Some(o), c) if c.is_none_or(|c| o < c) => {
                    depth += 1;
                    j = tag_end(s, o);
                }
                (_, Some(c)) => {
                    depth = depth.saturating_sub(1);
                    j = tag_end(s, c);
                    if depth == 0 {
                        break j;
                    }
                }
                _ => break s.len(),
            }
        };
    }
    out.push_str(&s[i.min(s.len())..]);
    out
}

fn strip_inline(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while let Some(lt) = s[i..].find('<').map(|k| i + k) {
        let name_at = if lower[lt + 1..].starts_with('/') { lt + 2 } else { lt + 1 };
        let name: String = lower[name_at..].chars().take_while(char::is_ascii_alphanumeric).collect();
        let after = lower[name_at + name.len()..].chars().next();
        let known = INLINE.contains(&name.as_str()) && after.is_some_and(|c| c == '>' || c == '/' || c.is_whitespace());
        match s[lt..].find('>').filter(|_| known).map(|k| lt + k + 1) {
            Some(end) if !s[lt + 1..end - 1].contains('<') => {
                out.push_str(&s[i..lt]);
                if matches!(name.as_str(), "br" | "p" | "div" | "hr") {
                    out.push('\n');
                }
                i = end;
            }
            _ => {
                out.push_str(&s[i..=lt]);
                i = lt + 1;
            }
        }
    }
    out.push_str(&s[i..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_comments_pictures_images_and_nested_details() {
        let body = "_⚠️ Potential issue_ | _🟠 Major_\n\n<!-- hidden -->\n**Guard the empty list.**\n\n\
<picture><source media=\"x\" srcset=\"a.png\"><img src=\"a.png\" alt=\"logo\"></picture>\
The loop reads `items[0]` before checking `Vec<String>` length.<img src=\"b.png\">\n\n\
<details>\n<summary>🤖 Prompt for AI Agents</summary>\n<details><summary>inner</summary>x</details>\nfix it\n</details>\n\
Tail <!-- unterminated";
        let text = clean(body);
        assert_eq!(
            text,
            "_⚠️ Potential issue_ | _🟠 Major_\n\n**Guard the empty list.**\n\n\
The loop reads `items[0]` before checking `Vec<String>` length.\n\nTail"
        );
    }

    #[test]
    fn a_summary_takes_the_first_bold_heading_or_else_the_first_sentence() {
        assert_eq!(summary("_Major_\n\n**Guard the empty list.**\n\nbody"), "Guard the empty list.");
        assert_eq!(summary("\n## Rename this. It shadows the import.\nmore"), "Rename this.");
        assert_eq!(summary("> quoted line without a stop"), "quoted line without a stop");
        assert_eq!(summary(""), "");
        assert_eq!(summary("**Do not** call this twice. Add a guard."), "Do not call this twice.");
        assert_eq!(
            summary("Please use a **cached** client\nfor reads. Then retry."),
            "Please use a cached client for reads."
        );
        let long = summary(&"word ".repeat(60));
        assert!(long.ends_with('…') && long.chars().count() <= SUMMARY_CHARS, "{long}");
    }

    #[test]
    fn clip_flattens_whitespace_and_cuts_on_a_word() {
        assert_eq!(clip("a\n\n  b", 10), "a b");
        assert_eq!(clip("alpha beta gamma delta", 15), "alpha beta…");
        assert_eq!(clip(&"x".repeat(20), 10), format!("{}…", "x".repeat(9)));
    }

    #[test]
    fn a_summary_and_an_excerpt_never_split_markdown() {
        crate::markdown::check::every_cut(SUMMARY_CHARS, 0, summary);
        crate::markdown::check::every_cut(EXCERPT_CHARS, 0, |s| clip(&clean(s), EXCERPT_CHARS));
    }
}
