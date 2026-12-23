use crate::jira::{adf_code_span, code_block, list_item, new_line};

const MAX_DEPTH: usize = 128;
const VOID: [&str; 5] = ["br", "hr", "img", "wbr", "jira-attachment-thumbnail"];
const BLOCKS: [&str; 9] = ["p", "div", "blockquote", "table", "tbody", "thead", "tr", "td", "th"];
const INLINE: [&str; 13] = ["a", "b", "strong", "i", "em", "u", "ins", "s", "del", "span", "font", "sup", "sub"];
const CARRIED: [&str; 13] = [
    "flow",
    "children",
    "child",
    "related",
    "parent",
    "part",
    "blocked",
    "blocked-by",
    "depends",
    "after",
    "track",
    "priority",
    "touches",
];

enum Node {
    Text(String),
    Element(Element),
}

#[derive(Default)]
struct Element {
    tag: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
}

impl Element {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn has_class(&self, class: &str) -> bool {
        self.attr("class").is_some_and(|c| c.split_whitespace().any(|c| c == class))
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for kid in &self.kids {
            match kid {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) if e.tag == "br" => out.push('\n'),
                Node::Element(e) => out.push_str(&e.text()),
            }
        }
        out
    }

    fn first_href(&self) -> Option<&str> {
        self.kids.iter().find_map(|kid| match kid {
            Node::Element(e) if e.tag == "a" => e.attr("href"),
            Node::Element(e) => e.first_href(),
            Node::Text(_) => None,
        })
    }
}

pub(crate) fn html_text(html: &str) -> Option<String> {
    let root = parse(html)?;
    let mut out = String::new();
    all(&root, &mut out)?;
    Some(out.trim().to_string())
}

pub(crate) fn carries(text: &str, plain: &str) -> bool {
    let mut held = signals(text);
    let mut last = None;
    signals(plain).all(|word| {
        let repeated = last.as_ref() == Some(&word);
        let found = repeated || held.any(|h| h == word);
        last = Some(word);
        found
    })
}

fn signals(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').filter_map(|word| {
        if is_key(word) {
            return Some(word.to_string());
        }
        CARRIED.iter().find(|c| c.eq_ignore_ascii_case(word)).map(|c| c.to_string())
    })
}

fn is_key(word: &str) -> bool {
    let Some((project, number)) = word.split_once('-') else { return false };
    project.len() > 1
        && project.starts_with(|c: char| c.is_ascii_uppercase())
        && project.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
}

fn parse(html: &str) -> Option<Element> {
    let mut open = vec![Element::default()];
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        push_text(open.last_mut()?, &rest[..at])?;
        rest = &rest[at + 1..];
        if let Some(close) = rest.strip_prefix('/') {
            let end = close.find('>')?;
            let done = open.pop().filter(|e| e.tag == close[..end].trim().to_ascii_lowercase())?;
            open.last_mut()?.kids.push(Node::Element(done));
            rest = &close[end + 1..];
            continue;
        }
        let (element, closed, after) = parse_tag(rest)?;
        rest = after;
        if closed || VOID.contains(&element.tag.as_str()) {
            open.last_mut()?.kids.push(Node::Element(element));
        } else {
            open.push(element);
        }
        if open.len() > MAX_DEPTH {
            return None;
        }
    }
    push_text(open.last_mut()?, rest)?;
    open.pop().filter(|_| open.is_empty())
}

fn push_text(into: &mut Element, raw: &str) -> Option<()> {
    if !raw.is_empty() {
        into.kids.push(Node::Text(decode(raw)?));
    }
    Some(())
}

fn parse_tag(raw: &str) -> Option<(Element, bool, &str)> {
    let name = raw.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').filter(|n| *n > 0)?;
    let mut element = Element { tag: raw[..name].to_ascii_lowercase(), ..Element::default() };
    let mut rest = &raw[name..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix('>') {
            return Some((element, false, after));
        }
        if let Some(after) = rest.strip_prefix("/>") {
            return Some((element, true, after));
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '"' | '\'' | '<'))?;
        if end == 0 {
            return None;
        }
        let attr = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let close = after[1..].find(quote)? + 1;
            value = decode(&after[1..close])?;
            rest = &after[close + 1..];
        }
        if element.attr(&attr).is_none() {
            element.attrs.push((attr, value));
        }
    }
}

fn decode(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let name = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '#').unwrap_or(rest.len());
        if name == 0 || !rest[name..].starts_with(';') {
            out.push('&');
            continue;
        }
        out.push(entity(&rest[..name])?);
        rest = &rest[name + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn entity(name: &str) -> Option<char> {
    if let Some(code) = name.strip_prefix('#') {
        let code = match code.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => code.parse(),
        };
        return char::from_u32(code.ok()?);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => return None,
    })
}

fn all(element: &Element, out: &mut String) -> Option<()> {
    element.kids.iter().try_for_each(|kid| write(kid, out))
}

fn write(node: &Node, out: &mut String) -> Option<()> {
    let element = match node {
        Node::Text(text) => {
            flow_text(text, out);
            return Some(());
        }
        Node::Element(element) => element,
    };
    match element.tag.as_str() {
        "br" => {
            trim_blank(out);
            out.push('\n');
        }
        "hr" => end_line(out),
        "img" | "wbr" | "jira-attachment-thumbnail" => {}
        "pre" => {
            let language = element.attr("class").into_iter().flat_map(str::split_whitespace);
            let language = language.filter_map(|c| c.strip_prefix("code-")).find(|l| *l != "none");
            end_line(out);
            code_block(&element.text(), language, out);
        }
        "tt" | "code" => {
            let text = element.text();
            if !text.is_empty() {
                adf_code_span(&text, out);
            }
        }
        "span" if element.has_class("jira-issue-macro") => out.push_str(element.first_href()?),
        "a" => link(element, out)?,
        "ul" | "ol" => list(element, out)?,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            end_line(out);
            out.push_str(&"#".repeat(usize::from(element.tag.as_bytes()[1] - b'0')));
            out.push(' ');
            all(element, out)?;
            end_line(out);
        }
        tag if BLOCKS.contains(&tag) => {
            end_line(out);
            all(element, out)?;
            end_line(out);
        }
        tag if INLINE.contains(&tag) => all(element, out)?,
        _ => return None,
    }
    Some(())
}

fn link(element: &Element, out: &mut String) -> Option<()> {
    let href = element.attr("href").filter(|h| h.contains(':') && !element.has_class("user-hover"));
    let Some(href) = href else { return all(element, out) };
    let mut text = String::new();
    all(element, &mut text)?;
    match text.trim() {
        "" => out.push_str(href),
        text if text == href => out.push_str(href),
        text => out.push_str(&format!("[{text}|{href}]")),
    }
    Some(())
}

fn list(element: &Element, out: &mut String) -> Option<()> {
    end_line(out);
    let mut number = element.attr("start").and_then(|n| n.parse().ok()).unwrap_or(1u64);
    for kid in &element.kids {
        let item = match kid {
            Node::Text(text) if text.trim().is_empty() => continue,
            Node::Element(item) if item.tag == "li" => item,
            _ => return None,
        };
        let marker = if element.tag == "ol" { format!("{number}. ") } else { "- ".into() };
        number = number.saturating_add(1);
        let mut inner = String::new();
        all(item, &mut inner)?;
        list_item(&marker, inner.trim_end(), out);
    }
    Some(())
}

fn flow_text(text: &str, out: &mut String) {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    for (i, word) in text.split(blank).enumerate() {
        if i > 0 && !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
        out.push_str(word);
    }
}

fn trim_blank(out: &mut String) {
    out.truncate(out.trim_end_matches(' ').len());
}

fn end_line(out: &mut String) {
    trim_blank(out);
    new_line(out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jira::adf_text;
    use crate::jira_flow_body::parse_jira_body;
    use serde_json::json;

    const SITE: &str = "acme.atlassian.net";

    #[test]
    fn reads_jira_cloud_html_as_the_cli_reads_the_same_adf() {
        let text = |t: &str| json!({"type": "text", "text": t});
        let link = |t: &str, href: &str| json!({"type": "text", "text": t, "marks": [{"type": "link", "attrs": {"href": href}}]});
        let code = |t: &str| json!({"type": "text", "text": t, "marks": [{"type": "code"}]});
        let para = |c: serde_json::Value| json!({"type": "paragraph", "content": c});
        let item = |c: serde_json::Value| json!({"type": "listItem", "content": c});
        let doc = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [text("Flow")]},
            para(json!([
                text("Parent: "), {"type": "inlineCard", "attrs": {"url": "https://acme.atlassian.net/browse/DEMO-1"}},
                {"type": "hardBreak"}, text("Blocked by: "), link("DEMO-2", "https://acme.atlassian.net/browse/DEMO-2"),
                text(" & "), {"type": "inlineCard", "attrs": {"url": "https://acme.atlassian.net/browse/DEMO-3"}}
            ])),
            {"type": "heading", "attrs": {"level": 3}, "content": [text("Children")]},
            {"type": "bulletList", "content": [
                item(json!([para(json!([text("DEMO-4")]))])),
                item(json!([para(json!([text("See "), code("a <b> `c`"), text(" too")])),
                    {"type": "orderedList", "attrs": {"order": 1}, "content": [item(json!([para(json!([text("DEMO-5")]))]))]}]))
            ]},
            {"type": "codeBlock", "attrs": {"language": "java"}, "content": [text("if (a < b) {\n    Blocked by: DEMO-6\n}")]},
            {"type": "codeBlock", "content": [text("## Flow\n- Track: demo")]},
            {"type": "blockquote", "content": [para(json!([text("quoted")]))]},
            {"type": "rule"},
            {"type": "panel", "attrs": {"panelType": "info"}, "content": [para(json!([text("Part of DEMO-7")]))]},
            {"type": "table", "content": [{"type": "tableRow", "content": [
                {"type": "tableHeader", "content": [para(json!([text("Name")]))]},
                {"type": "tableCell", "content": [para(json!([text("DEMO-8")]))]}
            ]}]}
        ]});
        let html = "<h2><a name=\"Flow\"></a>Flow</h2>\n\n<p>Parent: \n    <span class=\"jira-issue-macro resolved\" data-jira-key=\"DEMO-1\" >\n                <a href=\"https://acme.atlassian.net/browse/DEMO-1\" class=\"jira-issue-macro-key issue-link\"  title=\"Checkout\" >\n            <img class=\"icon\" src=\"https://acme.atlassian.net/icon?a=1&amp;b=2\" />\n            DEMO-1\n        </a>\n         <span class=\"aui-lozenge\">Done</span>\n            </span>\n<br/>\nBlocked by: <a href=\"https://acme.atlassian.net/browse/DEMO-2\" class=\"external-link\" rel=\"nofollow noreferrer\">DEMO-2</a> &amp; <a href=\"https://acme.atlassian.net/browse/DEMO-3\" title=\"smart-link\" class=\"external-link\">https://acme.atlassian.net/browse/DEMO-3</a></p>\n\n<h3><a name=\"Children\"></a>Children</h3>\n\n<ul>\n\t<li>DEMO-4</li>\n\t<li>See <tt>a &lt;b&gt; `c`</tt> too\n\t<ol>\n\t\t<li>DEMO-5</li>\n\t</ol>\n\t</li>\n</ul>\n\n\n<div class=\"code panel\" style=\"border-width: 1px;\"><div class=\"codeContent panelContent\">\n<pre class=\"code-java\"><span class=\"code-keyword\">if</span> (a &lt; b) {\n    Blocked by: DEMO-6\n}\n</pre>\n</div></div>\n<div class=\"preformatted panel\"><div class=\"preformattedContent panelContent\">\n<pre>## Flow\n- Track: demo\n</pre>\n</div></div>\n<blockquote>\n<p>quoted</p></blockquote>\n<hr />\n<div class=\"panel\"><div class=\"panelContent\">\n<p>Part of DEMO-7</p>\n</div></div>\n<div class='table-wrap'>\n<table class='confluenceTable'><tbody>\n<tr>\n<th class='confluenceTh'>Name</th>\n<td class='confluenceTd'>DEMO-8</td>\n</tr>\n</tbody></table>\n</div>\n";
        let read = html_text(html).unwrap();
        assert_eq!(read.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"), adf_text(&doc));
        assert_eq!(parse_jira_body(SITE, &read), parse_jira_body(SITE, &adf_text(&doc)));
    }

    #[test]
    fn holds_html_it_cannot_read_in_full() {
        for bad in [
            "<p>Blocked by <tt>DEMO-1</p></tt>",
            "<p>open",
            "<p>stray</p></p>",
            "<!-- ADF macro (type = 'table') -->",
            "<object><param name=\"a\" value=\"b\" /></object>",
            "<ul><p>not an item</p></ul>",
            "<p>&unknown;</p>",
            "<p title=>x</p>",
            "<",
            "<span class=\"jira-issue-macro\">DEMO-1</span>",
        ] {
            assert_eq!(html_text(bad), None, "{bad}");
        }
        assert_eq!(html_text(&"<b>".repeat(100_000)), None, "nesting is bounded");
        assert_eq!(html_text("<p>a &amp b&#33; &#x41;</p>").as_deref(), Some("a &amp b! A"));
        assert_eq!(html_text("").as_deref(), Some(""));
    }

    #[test]
    fn reads_mentions_images_and_attachments_as_text() {
        let html = "<p>Ask <a href=\"https://acme.atlassian.net/secure/ViewProfile.jspa?accountId=1\" class=\"user-hover\" rel=\"1\" rel=\"noreferrer\">Sam Doe</a> <img class=\"emoticon\" src=\"/sad.png\"/>, see <a href=\"/rest/api/3/attachment/content/1\">log.txt</a>.</p>";
        assert_eq!(html_text(html).as_deref(), Some("Ask Sam Doe , see log.txt."));
    }

    #[test]
    fn tells_when_the_html_dropped_a_reference_or_a_directive() {
        let plain = "Flow\nParent: \nhttps://acme.atlassian.net/browse/DEMO-1#icft=DEMO-1\nBlocked by: \nDEMO-2";
        assert!(carries(
            "## Flow\nParent: https://acme.atlassian.net/browse/DEMO-1\nBlocked by: [DEMO-2|https://x.example/browse/DEMO-2]",
            plain
        ));
        assert!(!carries("## Flow\nParent: https://acme.atlassian.net/browse/DEMO-1\nBlocked by:", plain));
        assert!(!carries("Parent: DEMO-1\nBlocked by: DEMO-2", plain));
        assert!(!carries("## Flow\nBlocked by: DEMO-2\nParent: DEMO-1", plain));
        assert!(carries("anything", "a plain sentence"));
    }
}
