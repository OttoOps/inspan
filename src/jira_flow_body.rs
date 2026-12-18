use crate::board::{Tracker, jira_site, parse_issue};
use crate::flow_body::{
    FenceTracker, RefRole, find_inline_code_end, is_boundary_after, is_boundary_before, is_placeholder, parse_heading,
    parse_touches_items, split_flow_kv, strip_wrappers,
};
use crate::jira::{JiraRef, resolve_on};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct JiraFlowBody {
    pub(crate) parents: Vec<JiraRef>,
    pub(crate) blockers: Vec<JiraRef>,
    pub(crate) children: Vec<JiraRef>,
    pub(crate) related: Vec<JiraRef>,
    pub(crate) unresolved: Vec<Unresolved>,
    pub(crate) track: Option<String>,
    pub(crate) priority: Option<String>,
    pub(crate) touches: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unresolved {
    pub(crate) role: RefRole,
    pub(crate) text: String,
}

pub(crate) fn parse_jira_body(site: &str, body: &str) -> JiraFlowBody {
    let site = jira_site(site).unwrap_or_else(|| site.trim().to_string());
    let plain = Parser::run(&site, false, body);
    if plain.saw_wiki { Parser::run(&site, true, body).finish() } else { plain.finish() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Text,
    NoFormat,
    Code,
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn backtick_run(bytes: &[u8], i: usize) -> usize {
    bytes[i..].iter().take_while(|b| **b == b'`').count()
}

fn code_spans(line: &str) -> Vec<(usize, usize, bool)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'`' => match find_inline_code_end(bytes, i) {
                Some((_, end)) => {
                    spans.push((i, end, false));
                    i = end;
                }
                None => i += backtick_run(bytes, i),
            },
            b'{' if bytes.get(i + 1) == Some(&b'{') => match line[i + 2..].find("}}") {
                Some(c) => {
                    spans.push((i, i + 2 + c + 2, true));
                    i += 2 + c + 2;
                }
                None => i += 2,
            },
            _ => i += 1,
        }
    }
    spans
}

fn rewrite_code(line: &str, span: impl Fn(&mut String, &str, bool)) -> String {
    let mut out = String::with_capacity(line.len());
    let mut kept = 0;
    for (start, end, monospace) in code_spans(line) {
        out.push_str(&line[kept..start]);
        span(&mut out, &line[start..end], monospace);
        kept = end;
    }
    out.push_str(&line[kept..]);
    out
}

fn ref_text(line: &str) -> String {
    rewrite_code(line, |out, span, _| out.extend(std::iter::repeat_n(' ', span.len())))
}

fn plain_text(line: &str) -> String {
    rewrite_code(line, |out, span, monospace| match monospace {
        true => {
            out.push('`');
            out.push_str(&span[2..span.len() - 2]);
            out.push('`');
        }
        false => out.push_str(span),
    })
}

fn macro_open(s: &str) -> Option<(Region, usize, usize)> {
    let masked = ref_text(s);
    let bytes = masked.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'{' if bytes.get(i + 1) == Some(&b'{') => i += 2,
            b'{' => {
                for (name, region) in [("{noformat", Region::NoFormat), ("{code", Region::Code)] {
                    if !starts_with_ci(&masked[i..], name) {
                        continue;
                    }
                    let after = &masked[i + name.len()..];
                    match after.as_bytes().first() {
                        Some(b'}') => return Some((region, i, i + name.len() + 1)),
                        Some(b':') => return after.find('}').map(|c| (region, i, i + name.len() + c + 1)),
                        _ => {}
                    }
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn macro_close(s: &str, region: Region) -> Option<(usize, usize)> {
    let closer = match region {
        Region::NoFormat => "{noformat}",
        Region::Code => "{code}",
        Region::Text => return None,
    };
    s.match_indices('{')
        .map(|(at, _)| at)
        .find(|&at| starts_with_ci(&s[at..], closer))
        .map(|at| (at, at + closer.len()))
}

fn jira_heading(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start();
    let b = t.as_bytes();
    if b.len() < 3 || !b[0].eq_ignore_ascii_case(&b'h') || !(b'1'..=b'6').contains(&b[1]) || b[2] != b'.' {
        return None;
    }
    let rest = &t[3..];
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then(|| (usize::from(b[1] - b'0'), rest.trim()))
}

pub(crate) fn opens_flow(text: &str) -> bool {
    let Some(first) = text.lines().find(|l| !l.trim().is_empty()) else { return false };
    let heading = jira_heading(first).or_else(|| parse_heading(first));
    heading.is_some_and(|(level, title)| section_kind(level, title) == Some(Kind::Flow))
}

fn plain_title(title: &str) -> String {
    let t = strip_wrappers(title).trim_end_matches(':').trim();
    let t = t.strip_prefix(['*', '_']).and_then(|x| x.strip_suffix(['*', '_'])).unwrap_or(t);
    t.trim().trim_end_matches(':').trim().to_ascii_lowercase()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Flow,
    Children,
    Related,
}

fn section_kind(level: usize, title: &str) -> Option<Kind> {
    match plain_title(title).as_str() {
        "flow" if level == 2 || level == 3 => Some(Kind::Flow),
        "children" | "child issues" => Some(Kind::Children),
        "related work" | "related issues" | "related" => Some(Kind::Related),
        _ => None,
    }
}

fn is_flow_key(key: &str) -> bool {
    matches!(key, "parent" | "blocked by" | "blocked-by" | "depends on" | "track" | "priority" | "touches")
}

fn strip_list_marker(line: &str) -> (bool, &str) {
    let s = line.trim_start();
    let s = s.trim_start_matches('>').trim_start();
    let run = s.bytes().take_while(|b| matches!(b, b'*' | b'#' | b'-' | b'+')).count();
    if run > 0 && s[run..].starts_with([' ', '\t']) {
        return (true, s[run..].trim_start());
    }
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && s[digits..].starts_with(['.', ')']) && s[digits + 1..].starts_with([' ', '\t']) {
        return (true, s[digits + 1..].trim_start());
    }
    (false, s)
}

fn strip_checkbox(s: &str) -> &str {
    for box_ in ["[ ]", "[x]", "[X]"] {
        if let Some(rest) = s.strip_prefix(box_) {
            return rest.trim_start();
        }
    }
    s
}

fn flow_kv(item: &str) -> Option<(String, &str)> {
    let (key, value) = split_flow_kv(item)?;
    let opener = key.chars().next().filter(|c| matches!(c, '*' | '_'));
    let value = opener.and_then(|c| value.strip_prefix(c)).map_or(value, str::trim_start);
    Some((key.trim_matches(['*', '_']).trim().to_string(), value))
}

fn strip_emphasis(s: &str) -> &str {
    s.trim_start_matches(['*', '_', ' ', '\t'])
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    Jira(JiraRef),
    Ambiguous(String),
    Other,
}

fn is_checkbox(inner: &str) -> bool {
    matches!(inner, "" | " " | "x" | "X")
}

fn is_url(s: &str) -> bool {
    starts_with_ci(s, "https://") || starts_with_ci(s, "http://")
}

fn token_end(s: &str, start: usize) -> usize {
    let mut from = start;
    if is_url(&s[start..])
        && let Some(auth) = s[start..].find("://").map(|o| start + o + 3)
        && s[auth..].starts_with('[')
        && let Some(c) = s[auth..].find(|c: char| c == ']' || c.is_whitespace())
        && s[auth + c..].starts_with(']')
    {
        from = auth + c + 1;
    }
    let stop =
        s[from..].find(|c: char| c.is_whitespace() || matches!(c, '|' | '[' | ']' | '<' | '>' | '"' | '?' | '#'));
    let path_end = stop.map_or(s.len(), |off| from + off);
    let whole = &s[start..start + trim_token(&s[start..path_end])];
    let cut = (!names_jira_issue(whole)).then(|| browse_key_cut(&s[from..path_end])).flatten();
    let end = match cut {
        Some(cut) => from + cut,
        None if s[path_end..].starts_with(['?', '#']) => query_end(s, path_end),
        None => path_end,
    };
    start + trim_token(&s[start..end])
}

fn browse_key_cut(path: &str) -> Option<usize> {
    path.match_indices("/browse/").find_map(|(at, m)| {
        let key = at + m.len();
        let bytes = path.as_bytes();
        let project = bytes[key..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
        if project == 0 || bytes.get(key + project) != Some(&b'-') {
            return None;
        }
        let digits = bytes[key + project + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
        let end = key + project + 1 + digits;
        (digits > 0 && matches!(bytes.get(end), Some(b',' | b';'))).then_some(end)
    })
}

fn names_jira_issue(url: &str) -> bool {
    parse_issue(url).is_some_and(|issue| issue.tracker == Tracker::Jira)
}

fn wiki_close(s: &str, open: usize, close: usize) -> usize {
    let Some(bar) = s[open + 1..close].find('|') else { return close };
    let target = after_blank(s, open + 1 + bar + 1);
    if !is_url(&s[target..]) {
        return close;
    }
    let end = token_end(s, target);
    if end <= close {
        return close;
    }
    s[end..].find(']').map_or(close, |c| end + c)
}

fn query_end(s: &str, at: usize) -> usize {
    let mut depth = 0usize;
    for (off, c) in s[at..].char_indices() {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => return at + off,
            ']' => depth -= 1,
            c if c.is_whitespace() || matches!(c, '|' | '<' | '>' | '"') => return at + off,
            _ => {}
        }
    }
    s.len()
}

fn trim_token(token: &str) -> usize {
    let mut opens = token.matches('(').count();
    let mut closes = token.matches(')').count();
    let mut end = token.len();
    while let Some(c) = token[..end].chars().next_back() {
        match c {
            ')' if closes > opens => closes -= 1,
            '(' => opens -= 1,
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' => {}
            _ => break,
        }
        end -= 1;
    }
    end
}

fn after_blank(s: &str, at: usize) -> usize {
    s.len() - s[at..].trim_start_matches([' ', '\t']).len()
}

fn md_destination(s: &str, start: usize) -> Result<(&str, usize), usize> {
    let open = after_blank(s, start);
    let (target, end) = if s[open..].starts_with('<') {
        let close = s[open + 1..].find(['<', '>']).map(|c| open + 1 + c);
        let close = close.filter(|c| s[*c..].starts_with('>')).ok_or(open + 1)?;
        (&s[open + 1..close], close + 1)
    } else {
        let end = token_end(s, open);
        (&s[open..end], end)
    };
    let mut at = after_blank(s, end);
    if at > end
        && let Some(quote) = s[at..].chars().next().filter(|c| matches!(c, '"' | '\'' | '('))
    {
        let closer = if quote == '(' { ')' } else { quote };
        at = after_blank(s, title_end(s, at + 1, closer).ok_or(end)?);
    }
    if s[at..].starts_with(')') { Ok((target, at + 1)) } else { Err(end) }
}

fn title_end(s: &str, from: usize, closer: char) -> Option<usize> {
    let mut chars = s[from..].char_indices();
    while let Some((off, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            c if c == closer => return Some(from + off + 1),
            '(' if closer == ')' => return None,
            _ => {}
        }
    }
    None
}

fn link_close(s: &str, open: usize, mut close: usize) -> Option<usize> {
    for _ in 0..2 {
        let inner = &s[open + 1..close];
        if !inner.rfind("://[").is_some_and(|at| !inner[at..].contains(']')) {
            break;
        }
        close = close + 1 + s[close + 1..].find(']')?;
    }
    Some(close)
}

fn is_emphasis(b: u8) -> bool {
    matches!(b, b'*' | b'_')
}

fn key_starts(bytes: &[u8], start: usize) -> bool {
    if start > 0 && is_emphasis(bytes[start - 1]) {
        return start == 1 || !bytes[start - 2].is_ascii_alphanumeric();
    }
    is_boundary_before(bytes, start)
}

fn key_ends(bytes: &[u8], end: usize) -> bool {
    match bytes.get(end) {
        Some(&b) if is_emphasis(b) => !bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric),
        _ => is_boundary_after(bytes, end),
    }
}

fn key_end(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if !bytes.get(start)?.is_ascii_uppercase() || !key_starts(bytes, start) {
        return None;
    }
    let mut i = start + bytes[start..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
    if bytes.get(i) != Some(&b'-') {
        return None;
    }
    i += 1;
    let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
    (digits > 0 && key_ends(bytes, i + digits)).then_some(i + digits)
}

struct Parser<'a> {
    site: &'a str,
    wiki: bool,
    out: JiraFlowBody,
    flow_parents: Vec<JiraRef>,
    region: Region,
    fences: FenceTracker,
    literal_fences: FenceTracker,
    sections: Vec<(Kind, usize)>,
    saved: Vec<(Kind, usize)>,
    inert: bool,
    list: Option<RefRole>,
    touches_list: bool,
    saw_wiki: bool,
}

impl<'a> Parser<'a> {
    fn new(site: &'a str, wiki: bool) -> Self {
        Self {
            site,
            wiki,
            out: JiraFlowBody::default(),
            flow_parents: Vec::new(),
            region: Region::Text,
            fences: FenceTracker::default(),
            literal_fences: FenceTracker::default(),
            sections: Vec::new(),
            saved: Vec::new(),
            inert: false,
            list: None,
            touches_list: false,
            saw_wiki: false,
        }
    }

    fn run(site: &'a str, wiki: bool, body: &str) -> Self {
        let mut parser = Self::new(site, wiki);
        for raw in body.lines() {
            parser.raw_line(raw);
        }
        parser
    }

    fn section(&self) -> Option<Kind> {
        self.sections.last().map(|(kind, _)| *kind)
    }

    fn finish(mut self) -> JiraFlowBody {
        let prose = std::mem::take(&mut self.out.parents);
        self.out.parents = self.flow_parents;
        for r in prose {
            push_unique(&mut self.out.parents, r);
        }
        self.out
    }

    fn end_list(&mut self) {
        self.list = None;
        self.touches_list = false;
    }

    fn raw_line(&mut self, raw: &str) {
        if self.region == Region::Text && self.fences.in_code(raw) {
            self.end_list();
            return;
        }
        if raw.trim().is_empty() {
            if self.region == Region::NoFormat {
                self.literal_fences.in_code(raw);
            }
            self.end_list();
            return;
        }
        let mut rest = raw;
        let mut at_start = true;
        loop {
            let split = match self.region {
                Region::Text => macro_open(rest).map(|(next, at, end)| (at, end, next)),
                Region::NoFormat | Region::Code => {
                    macro_close(rest, self.region).map(|(at, end)| (at, end, Region::Text))
                }
            };
            let Some((at, end, next)) = split else {
                self.content(rest, at_start);
                return;
            };
            self.content(&rest[..at], at_start);
            at_start &= rest[..at].trim().is_empty();
            self.switch(next);
            rest = &rest[end..];
        }
    }

    fn switch(&mut self, next: Region) {
        self.end_list();
        match (self.region, next) {
            (Region::Text, Region::NoFormat) => {
                self.saved = self.sections.clone();
                self.inert = self.section() == Some(Kind::Related);
                if self.section() != Some(Kind::Flow) {
                    self.sections.clear();
                }
                self.literal_fences = FenceTracker::default();
            }
            (Region::NoFormat, Region::Text) => {
                self.sections = std::mem::take(&mut self.saved);
                self.inert = false;
                self.literal_fences = FenceTracker::default();
            }
            _ => {}
        }
        self.region = next;
    }

    fn content(&mut self, text: &str, at_start: bool) {
        if text.trim().is_empty() {
            return;
        }
        match self.region {
            Region::Code => {}
            Region::NoFormat if self.inert || !at_start => {}
            Region::NoFormat if self.literal_fences.in_code(text) => self.end_list(),
            Region::NoFormat => self.line(true, text),
            Region::Text if at_start => self.line(false, text),
            Region::Text if self.section() == Some(Kind::Related) => self.related_line(&ref_text(text)),
            Region::Text => {}
        }
    }

    fn line(&mut self, literal: bool, raw: &str) {
        if !literal && jira_heading(raw).is_some() {
            self.saw_wiki = true;
        }
        if let Some((level, title)) = self.heading(literal, raw) {
            self.end_list();
            self.on_heading(literal, level, title);
            return;
        }
        match self.section() {
            Some(Kind::Flow) => self.flow_line(raw),
            _ if literal => {}
            Some(Kind::Related) => self.related_line(&ref_text(raw)),
            Some(Kind::Children) => self.child_line(&ref_text(raw)),
            None => {
                self.directive_line(&ref_text(raw));
            }
        }
    }

    fn heading<'l>(&self, literal: bool, line: &'l str) -> Option<(usize, &'l str)> {
        if let Some(h) = jira_heading(line) {
            return Some(h);
        }
        let (level, title) = parse_heading(line)?;
        if section_kind(level, title).is_some() {
            return Some((level, title));
        }
        if self.wiki && !literal {
            return None;
        }
        let item = matches!(self.leading(&ref_text(title)), Some((Found::Jira(_) | Found::Ambiguous(_), _)));
        (!item).then_some((level, title))
    }

    fn on_heading(&mut self, literal: bool, level: usize, title: &str) {
        while self.sections.last().is_some_and(|(_, at)| *at >= level) {
            self.sections.pop();
        }
        if self.section() == Some(Kind::Related) {
            return;
        }
        if let Some(kind) = section_kind(level, title).filter(|k| !literal || *k != Kind::Children) {
            self.sections.push((kind, level));
        }
    }

    fn flow_line(&mut self, line: &str) {
        let (marked, item) = strip_list_marker(line);
        let item = if marked { strip_checkbox(item) } else { item };
        let field = flow_kv(item).filter(|(key, _)| is_flow_key(key));
        if field.is_none() && marked {
            if self.touches_list {
                parse_touches_items(&plain_text(item), &mut self.out.touches);
                return;
            }
            if let Some(role) = self.list {
                self.refs(&ref_text(item), role, true, true);
                return;
            }
        }
        self.end_list();
        let Some((key, value)) = field else { return };
        let empty = value.trim().is_empty();
        match key.as_str() {
            "parent" if empty => self.list = Some(RefRole::Parent),
            "parent" => self.refs(&ref_text(value), RefRole::Parent, true, true),
            "blocked by" | "blocked-by" | "depends on" if empty => self.list = Some(RefRole::Blocker),
            "blocked by" | "blocked-by" | "depends on" => self.refs(&ref_text(value), RefRole::Blocker, true, true),
            "track" => keep_first(&mut self.out.track, &plain_text(value)),
            "priority" => keep_first(&mut self.out.priority, &plain_text(value)),
            "touches" if empty => self.touches_list = true,
            _ => parse_touches_items(&plain_text(value), &mut self.out.touches),
        }
    }

    fn directive_line(&mut self, line: &str) -> bool {
        let (marked, item) = strip_list_marker(line);
        let item = strip_emphasis(if marked { strip_checkbox(item) } else { item });
        for (kw, role) in [
            ("part of", RefRole::Parent),
            ("blocked by", RefRole::Blocker),
            ("blocked-by", RefRole::Blocker),
            ("depends on", RefRole::Blocker),
        ] {
            if !starts_with_ci(item, kw) {
                continue;
            }
            let tail = &item[kw.len()..];
            if tail.starts_with(|c: char| c.is_alphanumeric() || c == '-') {
                continue;
            }
            let colon = tail.trim_start_matches(['*', '_', ' ', '\t']).starts_with(':');
            let value = tail.trim_start_matches(['*', '_', ' ', '\t', ':']);
            self.refs(value, role, colon, false);
            return true;
        }
        false
    }

    fn child_line(&mut self, line: &str) {
        if self.directive_line(line) {
            return;
        }
        let (_, item) = strip_list_marker(line);
        let item = strip_emphasis(strip_checkbox(item));
        match self.leading(item) {
            Some((Found::Jira(r), _)) => push_unique(&mut self.out.children, r),
            Some((Found::Ambiguous(text), _)) => self.unresolved(RefRole::SubIssue, text),
            Some((Found::Other, _)) | None => {}
        }
    }

    fn related_line(&mut self, line: &str) {
        let closes: Vec<usize> = line.match_indices(']').map(|(i, _)| i).collect();
        let mut next_close = 0;
        let mut i = 0;
        while i < line.len() {
            while next_close < closes.len() && closes[next_close] <= i {
                next_close += 1;
            }
            match self.ref_at(line, i, || closes.get(next_close).copied()) {
                Some((found, end)) => {
                    if let Found::Jira(r) = found {
                        push_unique(&mut self.out.related, r);
                    }
                    i = end.max(i + 1);
                }
                None => i += line[i..].chars().next().map_or(1, char::len_utf8),
            }
        }
    }

    fn refs(&mut self, raw: &str, role: RefRole, strict: bool, flow: bool) {
        for piece in split_pieces(raw) {
            let piece = piece.trim();
            let piece = strip_prefix_word(piece, "and").or_else(|| piece.strip_prefix('&')).unwrap_or(piece);
            let piece = strip_emphasis(piece.trim());
            if piece.is_empty() || is_placeholder(piece) {
                continue;
            }
            let mut rest = piece;
            let mut any = false;
            while let Some((found, end)) = self.leading(rest) {
                match found {
                    Found::Jira(r) => {
                        any = true;
                        let dest = match role {
                            RefRole::Parent if flow => &mut self.flow_parents,
                            RefRole::Parent => &mut self.out.parents,
                            RefRole::Blocker => &mut self.out.blockers,
                            RefRole::SubIssue => &mut self.out.children,
                        };
                        push_unique(dest, r);
                    }
                    Found::Ambiguous(text) => {
                        any = true;
                        self.unresolved(role, text);
                    }
                    Found::Other => break,
                }
                rest = strip_emphasis(rest[end..].trim_start());
            }
            if !any && strict {
                self.unresolved(role, piece.to_string());
            }
        }
    }

    fn unresolved(&mut self, role: RefRole, text: String) {
        let item = Unresolved { role, text };
        if !self.out.unresolved.contains(&item) {
            self.out.unresolved.push(item);
        }
    }

    fn leading(&self, s: &str) -> Option<(Found, usize)> {
        let trimmed = s.trim_start();
        let lead = s.len() - trimmed.len();
        self.ref_at(trimmed, 0, || trimmed.find(']')).map(|(found, end)| (found, lead + end))
    }

    fn resolve(&self, raw: &str) -> Option<JiraRef> {
        resolve_on(self.site, raw.trim())
    }

    fn link(&self, alias: Option<&str>, target: &str, raw: &str) -> Found {
        let Some(to) = self.resolve(target) else { return Found::Other };
        let named = alias.map(strip_wrappers).and_then(|a| Some((is_url(a), self.resolve(a)?)));
        match named {
            Some((true, named)) if named != to => Found::Ambiguous(raw.to_string()),
            Some((false, named)) if named.key != to.key => Found::Ambiguous(raw.to_string()),
            _ => Found::Jira(to),
        }
    }

    fn ref_at(&self, s: &str, i: usize, close: impl FnOnce() -> Option<usize>) -> Option<(Found, usize)> {
        let tail = &s[i..];
        if tail.starts_with('[') {
            let close = wiki_close(s, i, link_close(s, i, close()?)?);
            let inner = &s[i + 1..close];
            if is_checkbox(inner) {
                return None;
            }
            if s[close + 1..].starts_with('(') {
                return Some(match md_destination(s, close + 2) {
                    Ok((target, end)) => (self.link(Some(inner), target, &s[i..end]), end),
                    Err(scanned) => (Found::Other, scanned.max(close + 1)),
                });
            }
            let end = close + 1;
            let found = match inner.split('|').collect::<Vec<_>>().as_slice() {
                [only] => self.link(None, only, &s[i..end]),
                [alias, target, ..] => self.link(Some(alias), target, &s[i..end]),
                [] => return None,
            };
            return Some((found, end));
        }
        if let Some(url) = tail.strip_prefix('<').filter(|u| is_url(u)) {
            let end = token_end(s, i + 1);
            if s[end..].starts_with('>') {
                let found = self.resolve(&url[..end - i - 1]).map_or(Found::Other, Found::Jira);
                return Some((found, end + 1));
            }
        }
        if is_url(tail) {
            let end = token_end(s, i);
            let found = self.resolve(&s[i..end]).map_or(Found::Other, Found::Jira);
            return Some((found, end));
        }
        let end = key_end(s, i)?;
        self.resolve(&s[i..end]).map(|r| (Found::Jira(r), end))
    }
}

fn keep_first(slot: &mut Option<String>, value: &str) {
    let v = strip_wrappers(value).trim();
    if slot.is_none() && !v.is_empty() && !is_placeholder(v) {
        *slot = Some(v.to_string());
    }
}

fn push_unique(list: &mut Vec<JiraRef>, r: JiraRef) {
    if !list.contains(&r) {
        list.push(r);
    }
}

fn strip_prefix_word<'s>(s: &'s str, word: &str) -> Option<&'s str> {
    let rest = s.get(word.len()..)?;
    (starts_with_ci(s, word) && rest.starts_with([' ', '\t'])).then(|| rest.trim_start())
}

fn md_link_end(s: &str, open: usize) -> Option<usize> {
    let close = link_close(s, open, open + 1 + s[open + 1..].find(']')?)?;
    if !s[close + 1..].starts_with('(') {
        return None;
    }
    md_destination(s, close + 2).ok().map(|(_, end)| end)
}

fn split_pieces(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut pieces = Vec::new();
    let (mut square, mut round) = (0usize, 0usize);
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let top = square == 0 && round == 0;
        match bytes[i] {
            b'h' | b'H' if top && is_url(&raw[i..]) && is_boundary_before(bytes, i) => {
                i = token_end(raw, i).max(i + 1);
                continue;
            }
            b'[' if top && let Some(end) = md_link_end(raw, i) => {
                i = end;
                continue;
            }
            b'[' => square += 1,
            b']' => square = square.saturating_sub(1),
            b'(' => round += 1,
            b')' => round = round.saturating_sub(1),
            b',' | b';' if top => {
                pieces.push(&raw[start..i]);
                start = i + 1;
            }
            b' ' | b'\t' if top => {
                let rest = &raw[i + 1..];
                let joiner = if strip_prefix_word(rest, "and").is_some() {
                    Some(3)
                } else if rest.starts_with("& ") {
                    Some(1)
                } else {
                    None
                };
                if let Some(len) = joiner {
                    pieces.push(&raw[start..i]);
                    start = i + 1 + len;
                    i = start;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    pieces.push(&raw[start..]);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "jira.example.com/jira";

    fn at(key: &str) -> JiraRef {
        JiraRef { site: SITE.into(), key: key.into() }
    }

    fn on(site: &str, key: &str) -> JiraRef {
        JiraRef { site: site.into(), key: key.into() }
    }

    fn keys(refs: &[JiraRef]) -> Vec<&str> {
        refs.iter().map(|r| r.key.as_str()).collect()
    }

    fn unresolved(p: &JiraFlowBody) -> Vec<(RefRole, &str)> {
        p.unresolved.iter().map(|u| (u.role, u.text.as_str())).collect()
    }

    #[test]
    fn a_checkbox_counts_only_after_a_list_marker() {
        let p = parse_jira_body(SITE, "* [X] **Part of** DEMO-1\n[ ] Blocked by: DEMO-2\n- [x]Depends on DEMO-3");
        assert_eq!((keys(&p.parents), keys(&p.blockers)), (vec!["DEMO-1"], vec!["DEMO-3"]));
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn reads_the_sample_child_description() {
        let body = "Part of [DEMO-100|https://jira.example.com/jira/browse/DEMO-100]
Blocked by: DEMO-101, DEMO-102

{noformat}
## Flow
- Parent: DEMO-100
- Blocked by: DEMO-101, DEMO-102
- Track: demo
- Priority: medium
{noformat}
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![at("DEMO-100")]);
        assert_eq!(p.blockers, vec![at("DEMO-101"), at("DEMO-102")]);
        assert_eq!(p.track.as_deref(), Some("demo"));
        assert_eq!(p.priority.as_deref(), Some("medium"));
        assert!(p.children.is_empty() && p.related.is_empty() && p.touches.is_empty());
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn a_key_and_its_browse_url_name_one_issue_only_on_the_same_site() {
        let body = "Blocked by: DEMO-7, https://jira.example.com/jira/browse/DEMO-7?focusedCommentId=1, \
                    https://JIRA.example.com:443/jira/browse/demo-7.
Part of https://other.example.com/browse/DEMO-100";
        let p = parse_jira_body("https://jira.example.com/jira/", body);
        assert_eq!(p.blockers, vec![at("DEMO-7")]);
        assert_eq!(p.parents, vec![on("other.example.com", "DEMO-100")]);
        let plain =
            parse_jira_body("jira.example.com", "Blocked by: DEMO-7, https://jira.example.com/jira/browse/DEMO-7");
        assert_eq!(plain.blockers, vec![on("jira.example.com", "DEMO-7"), at("DEMO-7")]);
        let http =
            parse_jira_body("http://jira.example.com:8080", "Part of http://jira.example.com:8080/browse/DEMO-1");
        assert_eq!(http.parents, vec![on("http://jira.example.com:8080", "DEMO-1")]);
    }

    #[test]
    fn a_comma_in_a_browse_url_query_does_not_split_the_list() {
        let body = "Blocked by: https://jira.example.com/jira/browse/DEMO-1?issues=DEMO-2,DEMO-3, DEMO-4";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.blockers), vec!["DEMO-1", "DEMO-4"]);
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn a_browse_url_ends_at_its_key_or_after_its_whole_query() {
        let body = "Blocked by: https://jira.example.com/jira/browse/DEMO-1,DEMO-2;DEMO-3
Blocked by: https://jira.example.com/jira/browse/DEMO-4?issues=[x],DEMO-5 and DEMO-6
Blocked by: https://jira.example.com/jira/browse/DEMO-7#c(1), DEMO-8
Blocked by: [map|https://jira.example.com/jira/browse/DEMO-9?q=[x]DEMO-10], DEMO-11
Part of https://jira.example.com/browse/DEMO-1.stage/browse/DEMO-12";
        let p = parse_jira_body(SITE, body);
        assert_eq!(
            keys(&p.blockers),
            vec!["DEMO-1", "DEMO-2", "DEMO-3", "DEMO-4", "DEMO-6", "DEMO-7", "DEMO-8", "DEMO-9", "DEMO-11"]
        );
        assert_eq!(p.parents, vec![on("jira.example.com/browse/DEMO-1.stage", "DEMO-12")]);
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn a_markdown_link_ends_after_its_whole_destination_and_title() {
        let body = "Blocked by: [map](https://jira.example.com/jira/browse/DEMO-7 \"Map (old) DEMO-8\")
Blocked by: [a](<https://jira.example.com/jira/browse/DEMO-1> 'it\\'s DEMO-9'), [b](DEMO-2 (old DEMO-10))
Blocked by: <https://jira.example.com/jira/browse/DEMO-3>
Blocked by: [map](https://jira.example.com/jira/browse/DEMO-12 \"Map ), DEMO-13\"), DEMO-14

## Children
- [c](<https://jira.example.com/jira/browse/DEMO-4> \"see DEMO-11\")
- [d](https://jira.example.com/jira/browse/DEMO-5?a=(b))";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.blockers), vec!["DEMO-7", "DEMO-1", "DEMO-2", "DEMO-3", "DEMO-12", "DEMO-14"]);
        assert_eq!(keys(&p.children), vec!["DEMO-4", "DEMO-5"]);
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn reads_ipv6_browse_urls_in_every_link_form() {
        let site = "http://[2001:db8::1]:8080/jira";
        let body = "Blocked by: http://[2001:db8::1]:8080/jira/browse/DEMO-1, \
                    [DEMO-2|http://[2001:db8::1]:8080/jira/browse/DEMO-2], \
                    [the map](http://[2001:db8::1]:8080/jira/browse/DEMO-3), DEMO-4";
        let p = parse_jira_body(site, body);
        let site = jira_site(site).expect("an IPv6 site");
        let want: Vec<JiraRef> = ["DEMO-1", "DEMO-2", "DEMO-3", "DEMO-4"].iter().map(|k| on(&site, k)).collect();
        assert_eq!(p.blockers, want);
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn reads_a_plain_flow_block_with_lists_and_touches() {
        let body = "h2. Flow
* *Parent:* [the map|https://jira.example.com/jira/browse/DEMO-100]
* Blocked by:
** DEMO-101
** [DEMO-102|https://jira.example.com/jira/browse/DEMO-102] and DEMO-103
* Track: {{jira-maps}}
* Priority: high
* Touches: {{src/a.rs}}, `src/b.rs`
* Touches:
** {{src/c.rs}}
** `src/example:config.rs`
** src/d.rs

h2. Notes
* Track: ignored
* Parent: DEMO-999
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![at("DEMO-100")]);
        assert_eq!(keys(&p.blockers), vec!["DEMO-101", "DEMO-102", "DEMO-103"]);
        assert_eq!(p.track.as_deref(), Some("jira-maps"));
        assert_eq!(p.priority.as_deref(), Some("high"));
        assert_eq!(p.touches, vec!["src/a.rs", "src/b.rs", "src/c.rs", "src/example:config.rs", "src/d.rs"]);
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn a_multiline_flow_field_ends_where_its_list_ends() {
        let body = "## Flow
- Touches:
  - src/a.rs
This is the plan.
- Blocked by:
  - DEMO-1
DEMO-2 is an example.
- Priority: low
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.touches, vec!["src/a.rs"]);
        assert_eq!(p.blockers, vec![at("DEMO-1")]);
        assert_eq!(p.priority.as_deref(), Some("low"));
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn flow_parents_come_before_part_of_parents_and_track_keeps_the_first() {
        let body = "Part of DEMO-5

## Flow
- Parent: DEMO-100
- Track: first
- Track: second
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.parents), vec!["DEMO-100", "DEMO-5"]);
        assert_eq!(p.track.as_deref(), Some("first"));
    }

    #[test]
    fn reads_a_maps_children_apart_from_its_related_work() {
        let body = "This map tracks the rollout. See DEMO-1 for history.

h2. Children
* [DEMO-101|https://jira.example.com/jira/browse/DEMO-101] Build the parser
* DEMO-102 (blocked by DEMO-101)
# https://jira.example.com/jira/browse/DEMO-103
- [ ] DEMO-104
DEMO-105 on its own line
Discuss DEMO-106 later
* [design doc|https://docs.example.com/design]

h3. Status
* DEMO-107 stays a child under a deeper heading

h2. Related work
* DEMO-200 lives in another project
Blocked by: DEMO-201
# Part of DEMO-202
* [OPS-5|https://jira.example.com/jira/browse/OPS-5], https://jira.example.com/jira/browse/OPS-6

h2. Notes
* DEMO-300
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.children), vec!["DEMO-101", "DEMO-102", "DEMO-103", "DEMO-104", "DEMO-105", "DEMO-107"]);
        assert_eq!(keys(&p.related), vec!["DEMO-200", "DEMO-201", "DEMO-202", "OPS-5", "OPS-6"]);
        assert!(p.parents.is_empty() && p.blockers.is_empty());
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn related_work_keeps_its_subsections_and_literal_blocks() {
        let body = "h2. Related work
h3. Flow
- Blocked by: DEMO-2
h3. Children
* DEMO-4
{noformat}
## Flow
- Blocked by: DEMO-3
{noformat}
* DEMO-5

h2. Children
* DEMO-6
";
        let p = parse_jira_body(SITE, body);
        assert!(p.blockers.is_empty() && p.parents.is_empty(), "{p:?}");
        assert_eq!(keys(&p.related), vec!["DEMO-2", "DEMO-4", "DEMO-5"]);
        assert_eq!(keys(&p.children), vec!["DEMO-6"]);
    }

    #[test]
    fn markdown_children_and_numbered_wiki_items_stay_in_the_section() {
        let body = "## Children
# DEMO-1
## DEMO-2
- DEMO-3

## Related work
- DEMO-4

## [Notes](https://docs.example.com/notes)
- DEMO-5
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.children), vec!["DEMO-1", "DEMO-2", "DEMO-3"]);
        assert_eq!(keys(&p.related), vec!["DEMO-4"]);
    }

    #[test]
    fn a_wiki_description_reads_hash_lines_as_numbered_items() {
        let body = "h2. Related work
# Blocked by: DEMO-1
# DEMO-2

## Flow
- Track: wiki
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.related), vec!["DEMO-1", "DEMO-2"]);
        assert!(p.blockers.is_empty());
        assert_eq!(p.track.as_deref(), Some("wiki"));
    }

    #[test]
    fn keys_in_code_produce_no_references() {
        let body = "Blocked by: `DEMO-1`, {{DEMO-2}}

{code:java}
Blocked by: DEMO-3
Part of DEMO-4
{code}

```text
## Flow
- Parent: DEMO-5
Blocked by: DEMO-6
```

{noformat}
Blocked by: DEMO-7
h2. Children
* DEMO-8
{noformat}

{code}h2. Children{code}
* DEMO-9

h2. Children
{code}
* DEMO-10
{code}
~~~
* DEMO-11
~~~
* {{a ``DEMO-13`` b}} and {{``DEMO-14}}
* DEMO-12
";
        let p = parse_jira_body(SITE, body);
        assert!(p.parents.is_empty(), "{:?}", p.parents);
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
        assert_eq!(keys(&p.children), vec!["DEMO-12"]);
    }

    #[test]
    fn backtick_and_monospace_spans_mask_each_other_in_one_pass() {
        let body = "Blocked by: `{{` }} `DEMO-1`, {{ ` }} DEMO-2 `DEMO-3`
- `{{` and {{ {code} }}
Blocked by: DEMO-4

## Flow
- Touches: {{src/a.rs}}, `src/{{b}}.rs`";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.blockers), vec!["DEMO-2", "DEMO-4"]);
        assert_eq!(p.touches, vec!["src/a.rs", "src/{{b}}.rs"]);
    }

    #[test]
    fn wiki_mode_comes_from_visible_headings_only() {
        let body = "```
h2. Example
```
{code}
h2. Example
{code}
{noformat}
h2. Example
{noformat}
# Part of DEMO-1
# Notes
- DEMO-2
";
        let p = parse_jira_body(SITE, body);
        assert!(p.parents.is_empty(), "{:?}", p.parents);
        let wiki = parse_jira_body(SITE, &format!("h2. Notes\n{body}"));
        assert_eq!(wiki.parents, vec![at("DEMO-1")]);
    }

    #[test]
    fn code_examples_of_wiki_macros_open_no_region() {
        let body = "~~~
{code}sample{code}
Blocked by: DEMO-1
~~~
Wrap examples in `{code}`, \\{code} or {{code}} blocks.
Blocked by: DEMO-2
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.blockers, vec![at("DEMO-2")]);
    }

    #[test]
    fn fences_inside_quotes_and_list_items_are_code() {
        let body = "> ```text
> Blocked by: DEMO-1
> ```
- example:
  ```
  Blocked by: DEMO-2
  ```
Blocked by: DEMO-3
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.blockers, vec![at("DEMO-3")]);
    }

    #[test]
    fn a_flow_block_inside_noformat_ends_with_it() {
        let body = "{noformat}## Flow
- Parent: DEMO-100
{noformat}
- Track: outside
- Parent: DEMO-999

## Flow
{noformat}
- Blocked by: DEMO-101
## Example
- Track: example
{noformat}
- Priority: low
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![at("DEMO-100")]);
        assert_eq!(p.blockers, vec![at("DEMO-101")]);
        assert_eq!(p.track, None);
        assert_eq!(p.priority.as_deref(), Some("low"));
    }

    #[test]
    fn a_noformat_block_keeps_the_section_around_it() {
        let body = "h2. Children
* DEMO-1
{noformat}
* DEMO-2
## Flow
- Parent: DEMO-100
{noformat}
* DEMO-3
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.children), vec!["DEMO-1", "DEMO-3"]);
        assert_eq!(p.parents, vec![at("DEMO-100")]);
    }

    #[test]
    fn related_work_inside_children_or_flow_is_its_own_scope() {
        let body = "## Children
- DEMO-1
### Related work
- DEMO-2
#### Children
- DEMO-3
### Notes
- DEMO-4

## Flow
- Parent: DEMO-100
### Related work
- Parent: DEMO-101
### Ordering
- Blocked by: DEMO-102
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(keys(&p.children), vec!["DEMO-1", "DEMO-4"]);
        assert_eq!(keys(&p.related), vec!["DEMO-2", "DEMO-3", "DEMO-101"]);
        assert_eq!(p.parents, vec![at("DEMO-100")]);
        assert_eq!(p.blockers, vec![at("DEMO-102")]);
    }

    #[test]
    fn fences_inside_noformat_are_code_and_end_with_it() {
        let body = "{noformat}
## Flow
```text
## Flow
- Parent: DEMO-1

- Blocked by: DEMO-2
```
- Blocked by: DEMO-3
~~~
{noformat}
Blocked by: DEMO-4
{noformat}
- Parent: DEMO-5
{noformat}
";
        let p = parse_jira_body(SITE, body);
        assert!(p.parents.is_empty(), "{:?}", p.parents);
        assert_eq!(keys(&p.blockers), vec!["DEMO-3", "DEMO-4"]);
    }

    #[test]
    fn markdown_headings_inside_noformat_end_its_flow_block_in_a_wiki_description() {
        let body = "h2. Overview
{noformat}
## Flow
- Parent: DEMO-1
## Example
- Blocked by: DEMO-2
# DEMO-3
{noformat}
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![at("DEMO-1")]);
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
    }

    #[test]
    fn text_after_an_inline_macro_does_not_start_a_line() {
        let body = "Example {code}print(){code} Part of DEMO-1
{noformat}x{noformat} Blocked by: DEMO-2
{noformat}## Flow
- Parent: DEMO-3
{noformat}
h2. Related work
See {code}x{code} DEMO-4
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![at("DEMO-3")]);
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
        assert_eq!(p.related, vec![at("DEMO-4")]);
    }

    #[test]
    fn reports_references_it_cannot_resolve() {
        let body = "Blocked by: design sign-off, DEMO-5, #1201, [DEMO-6|https://jira.example.com/jira/browse/DEMO-7]
Blocked by: none
Blocked by the outage last week
Part of the rollout

h2. Flow
- Parent: [map|https://docs.example.com/map]
- Blocked by: n/a
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.blockers, vec![at("DEMO-5")]);
        assert!(p.parents.is_empty());
        assert_eq!(
            unresolved(&p),
            vec![
                (RefRole::Blocker, "design sign-off"),
                (RefRole::Blocker, "#1201"),
                (RefRole::Blocker, "[DEMO-6|https://jira.example.com/jira/browse/DEMO-7]"),
                (RefRole::Parent, "[map|https://docs.example.com/map]"),
            ]
        );
    }

    #[test]
    fn a_link_label_conflicts_only_when_it_names_another_issue() {
        let body = "Part of [DEMO-7|https://other.example.com/jira/browse/DEMO-7]
Blocked by: [DEMO-6](https://jira.example.com/jira/browse/DEMO-7 \"Map\"), \
            [https://jira.example.com/jira/browse/DEMO-8|https://other.example.com/jira/browse/DEMO-8], \
            [the map](https://jira.example.com/jira/browse/DEMO-9 \"Map\"), [DEMO-1](https://docs.example.com/x \"y\")
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![on("other.example.com/jira", "DEMO-7")]);
        assert_eq!(p.blockers, vec![at("DEMO-9")]);
        assert_eq!(
            unresolved(&p),
            vec![
                (RefRole::Blocker, "[DEMO-6](https://jira.example.com/jira/browse/DEMO-7 \"Map\")"),
                (
                    RefRole::Blocker,
                    "[https://jira.example.com/jira/browse/DEMO-8|https://other.example.com/jira/browse/DEMO-8]"
                ),
                (RefRole::Blocker, "[DEMO-1](https://docs.example.com/x \"y\")"),
            ]
        );
    }

    #[test]
    fn reads_smart_links_markdown_links_and_spaced_lists() {
        let body = "Part of [https://jira.example.com/jira/browse/DEMO-100|https://jira.example.com/jira/browse/DEMO-100|smart-link]
Blocked by: [the parser](https://jira.example.com/jira/browse/DEMO-101) DEMO-102; DEMO-103 & DEMO-104, and DEMO-105
Depends on DEMO-106 until the API lands (see DEMO-999)
* *Blocked-by:* _DEMO-107_
";
        let p = parse_jira_body(SITE, body);
        assert_eq!(p.parents, vec![at("DEMO-100")]);
        assert_eq!(
            keys(&p.blockers),
            vec!["DEMO-101", "DEMO-102", "DEMO-103", "DEMO-104", "DEMO-105", "DEMO-106", "DEMO-107"]
        );
        assert!(p.unresolved.is_empty(), "{:?}", p.unresolved);
    }

    #[test]
    fn ignores_words_that_only_look_like_keys() {
        let body = "Blocked by: UTF8 support, demo-5, X-1, DEMO-0, DEMO-5a
Part of: the map at https://jira.example.com/jira/projects/DEMO
";
        let p = parse_jira_body(SITE, body);
        assert!(p.blockers.is_empty() && p.parents.is_empty());
        assert_eq!(p.unresolved.len(), 6, "{:?}", p.unresolved);
    }

    #[test]
    fn scanning_long_lines_of_brackets_stays_linear() {
        let opens = format!("h2. Related work\n{}DEMO-1", "[".repeat(60_000));
        assert_eq!(keys(&parse_jira_body(SITE, &opens).related), vec!["DEMO-1"]);
        let links = format!("h2. Related work\n{}DEMO-2", "[a](x [http://[".repeat(5_000));
        assert_eq!(keys(&parse_jira_body(SITE, &links).related), vec!["DEMO-2"]);
        let titles = format!("h2. Related work\n{}DEMO-3", "[a](x (".repeat(5_000));
        assert_eq!(keys(&parse_jira_body(SITE, &titles).related), vec!["DEMO-3"]);
        let angles = format!("h2. Related work\n{}DEMO-4", "[a](<".repeat(5_000));
        assert_eq!(keys(&parse_jira_body(SITE, &angles).related), vec!["DEMO-4"]);
        let queries = format!("h2. Related work\n{}DEMO-5", "[a](https://jira.example.com/p?".repeat(5_000));
        assert!(parse_jira_body(SITE, &queries).related.is_empty());
    }
}
