//! Shortens text that agents and people write in Markdown, without cutting inside a link, code span, bold or italic
//! run, or ref token. `web/src/panes/markdown.ts` reads the result, so what counts as each one here follows its rules
//! and limits. `docs/src/board-text.md` lists the callers.

use std::ops::Range;

#[cfg(test)]
pub(crate) mod check;

const LOOKAHEAD: usize = 6000;
const LABEL_MAX: usize = 500;
const LABEL_DEPTH: usize = 16;
const DEST_MAX: usize = 2000;
const URL_MAX: usize = 4096;
const CODE_MAX: usize = 501;
const STRONG_MAX: usize = 1001;
const SLANT_UNITS: usize = 300;
const TOKEN_KINDS: [&str; 6] = ["card", "commit", "issue", "pr", "ticket", "worker"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Fence,
    Link,
    Url,
    CutUrl,
    Code,
    Strong,
    Slant,
    Token,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    kind: Kind,
    at: Range<usize>,
    words: Range<usize>,
}

/// At most `max` characters of `text`, then `...` when some are left out. When a link, run or code span takes up most
/// of the room, its words stand in for it.
pub fn cut(text: &str, max: usize) -> String {
    shorten(text, max, "...", false)
}

/// Like [`cut`], with the `...` counted in `max`.
pub fn fit(text: &str, max: usize) -> String {
    if text.chars().nth(max).is_none() { text.to_string() } else { cut(text, max.saturating_sub(3)) }
}

/// `text` on one line of at most `max` characters, ending on a whole word and a `…` when some are left out.
pub fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().nth(max).is_none() { flat } else { shorten(&flat, max.saturating_sub(1), "\u{2026}", true) }
}

/// At most `max` characters of `text`, with nothing to show that some are left out.
pub fn head(text: &str, max: usize) -> String {
    shorten(text, max, "", false)
}

/// Like [`head`], ending on a whole word.
pub fn head_words(text: &str, max: usize) -> String {
    shorten(text, max, "", true)
}

/// The byte offset of the first of `any` in `text` that is not inside a link, run, code span or ref token.
pub fn find(text: &str, any: &[&str]) -> Option<usize> {
    let s: Vec<char> = text.chars().take(LOOKAHEAD).collect();
    let spans = spans(&s, s.len());
    let mut hits: Vec<usize> = any.iter().flat_map(|p| text.match_indices(p).map(|(i, _)| i)).collect();
    hits.sort_unstable();
    hits.into_iter().find(|&i| {
        let at = text[..i].chars().count();
        !spans.iter().any(|p| p.at.contains(&at))
    })
}

/// `text` without the marks of its bold runs.
pub fn unbold(text: &str) -> String {
    unwrap(text, Kind::Strong)
}

/// `text` with each whole link's words in place of the link.
pub fn unlink(text: &str) -> String {
    unwrap(text, Kind::Link)
}

fn unwrap(text: &str, kind: Kind) -> String {
    fn read(s: &[char], kind: Kind, out: &mut String) {
        let mut from = 0;
        for p in spans(s, s.len()) {
            out.extend(&s[from..p.at.start]);
            from = p.at.end;
            if p.kind == kind && (kind != Kind::Link || s[from - 1] == ')') {
                read(&s[p.words], kind, out);
            } else if matches!(p.kind, Kind::Link | Kind::Strong | Kind::Slant) {
                out.extend(&s[p.at.start..p.words.start]);
                read(&s[p.words.clone()], kind, out);
                out.extend(&s[p.words.end..p.at.end]);
            } else {
                out.extend(&s[p.at]);
            }
        }
        out.extend(&s[from..]);
    }
    let mut out = String::with_capacity(text.len());
    read(&text.chars().collect::<Vec<_>>(), kind, &mut out);
    out
}

fn shorten(text: &str, max: usize, mark: &str, by_word: bool) -> String {
    let s: Vec<char> = text.chars().take(max + LOOKAHEAD).collect();
    if s.len() <= max {
        return text.to_string();
    }
    let kept = keep(&s, max, mark, by_word);
    let bare = kept.trim_end_matches(['.', '\u{2026}']);
    let dots = !mark.is_empty() && (kept.ends_with('\u{2026}') || run(&s, bare.chars().count(), '.') >= 3);
    let kept = if dots { bare.trim_end_matches(' ') } else { &kept };
    format!("{kept}{mark}")
}

/// The start of `s` that fits `max` and that the board still reads the same way with `mark` after it. A bare URL would
/// take in a mark set against it and a code fence would no longer close, so they leave room for a space or a new line.
fn keep(s: &[char], max: usize, mark: &str, by_word: bool) -> String {
    let source = spans(s, max);
    let over = source.last().filter(|p| p.at.end > max);
    let mut end = match over {
        Some(p) if p.kind == Kind::Fence && p.words.start < max => p.words.end.min(max),
        Some(p) => p.at.start,
        None if s.len() <= max => s.len(),
        None if by_word => word_end(s, max, &source),
        None => max,
    };
    if let Some(p) = over.filter(|p| p.kind != Kind::Fence && p.at.start * 2 < max) {
        let words = words_of(s, p, max - p.at.start, mark, by_word);
        let start = p.at.start - loose(&s[solid(&source, p.at.start)..p.at.start], |_| false);
        let lead: String = s[..start].iter().collect();
        if !words.trim().is_empty() {
            let said: Vec<char> = words.chars().collect();
            let mut want: Vec<Span> = source.iter().filter(|p| p.at.end <= start).cloned().collect();
            want.extend(
                spans(&said, said.len()).into_iter().map(|p| Span { at: p.at.start + start..p.at.end + start, ..p }),
            );
            if changed(&want, &format!("{lead}{words}{mark}"), start + said.len()).is_none() {
                return format!("{lead}{words}");
            }
        }
    }
    loop {
        end -= loose(&s[solid(&source, end)..end], space);
        let last = source.iter().rev().find(|p| p.at.end <= end).filter(|p| match p.kind {
            Kind::Url => s[p.at.start] != '<' && s[p.at.end..end].iter().all(|&c| c == '.'),
            Kind::Fence => p.at.end == end && p.words.end < end,
            _ => false,
        });
        let kept = match last.filter(|_| !mark.is_empty()) {
            Some(p) if p.at.end < max => {
                end = p.at.end;
                s[..end].iter().collect::<String>() + if p.kind == Kind::Url { " " } else { "\n" }
            }
            Some(p) => {
                end = if p.kind == Kind::Url { p.at.start } else { p.words.end };
                continue;
            }
            None => s[..end].iter().collect(),
        };
        match changed(&source, &format!("{kept}{mark}"), end) {
            Some(at) => end = at,
            None => return kept,
        }
    }
}

fn solid(spans: &[Span], end: usize) -> usize {
    spans.iter().rev().find(|p| p.at.end <= end).map_or(0, |p| p.at.end)
}

fn loose(s: &[char], also: fn(char) -> bool) -> usize {
    s.iter().rev().take_while(|&&c| matches!(c, '*' | '_' | '`' | '[') || also(c)).count()
}

/// Where the first `end` characters of `text` start to read differently from the source they come from.
fn changed(source: &[Span], text: &str, end: usize) -> Option<usize> {
    let read = spans(&text.chars().collect::<Vec<_>>(), end);
    let mut was = source.iter().filter(|p| p.at.end <= end || p.kind == Kind::Fence && p.at.start < end);
    let mut now = read.iter();
    loop {
        match (was.next(), now.next()) {
            (None, None) => return None,
            (Some(a), Some(b)) if (a.kind, a.at.start) == (b.kind, b.at.start) => {
                if a.at.end != b.at.end && a.kind != Kind::Fence {
                    return Some(a.at.start);
                }
            }
            (a, b) => return a.into_iter().chain(b).map(|p| p.at.start).min(),
        }
    }
}

fn word_end(s: &[char], max: usize, spans: &[Span]) -> usize {
    if space(s[max]) {
        return max;
    }
    let last = (max / 2 + 1..max).rev().find(|&i| space(s[i]) && !spans.iter().any(|p| p.at.contains(&i)));
    last.unwrap_or(max)
}

fn words_of(s: &[char], p: &Span, room: usize, mark: &str, by_word: bool) -> String {
    let inner = &s[p.words.clone()];
    match p.kind {
        Kind::Url | Kind::CutUrl if p.at.start == 0 => inner.iter().take(room).collect(),
        Kind::Url | Kind::CutUrl | Kind::Fence => String::new(),
        Kind::Code => {
            let end = (0..inner.len().min(room)).find(|&i| marks(inner, i)).unwrap_or(inner.len().min(room));
            inner[..end].iter().collect::<String>().trim_end().to_string()
        }
        Kind::Link | Kind::Token => label(&keep(inner, room, mark, by_word).chars().collect::<Vec<_>>()),
        Kind::Strong | Kind::Slant => keep(inner, room, mark, by_word),
    }
}

/// A label's words up to its first URL. Links inside a label show only their own words.
fn label(s: &[char]) -> String {
    fn read(s: &[char], out: &mut String) -> bool {
        let mut from = 0;
        for p in spans(s, s.len()) {
            out.extend(&s[from..p.at.start]);
            from = p.at.end;
            let inner = &s[p.words];
            let linked = |p: &Span| matches!(p.kind, Kind::Link | Kind::Url | Kind::CutUrl);
            let whole = match p.kind {
                Kind::Url | Kind::CutUrl => false,
                Kind::Link => read(inner, out),
                Kind::Strong | Kind::Slant if spans(inner, inner.len()).iter().any(linked) => read(inner, out),
                _ => {
                    out.extend(&s[p.at]);
                    true
                }
            };
            if !whole {
                return false;
            }
        }
        out.extend(&s[from..]);
        true
    }
    let mut out = String::new();
    read(s, &mut out);
    out.trim_end().to_string()
}

fn marks(s: &[char], i: usize) -> bool {
    let beside = |at: Option<usize>| at.and_then(|at| s.get(at)).is_some_and(|c| c.is_alphanumeric());
    match s[i] {
        '`' | '*' | '[' | ']' | '<' => true,
        '_' => !(beside(i.checked_sub(1)) && beside(Some(i + 1))),
        'h' => scheme(s, i).is_some(),
        _ => false,
    }
}

fn space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn run(s: &[char], i: usize, c: char) -> usize {
    s[i..].iter().take_while(|&&x| x == c).count()
}

fn starts(s: &[char], i: usize, with: &str) -> bool {
    with.chars().enumerate().all(|(n, c)| s.get(i + n) == Some(&c))
}

/// Every span that starts before `stop`, in order and side by side.
fn spans(s: &[char], stop: usize) -> Vec<Span> {
    let masked = mask(s);
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len().min(stop) {
        if (i == 0 || s[i - 1] == '\n')
            && let Some((end, words)) = fence_at(s, i)
        {
            out.push(Span { kind: Kind::Fence, at: i..end, words });
            i = end;
            continue;
        }
        match span_at(s, &masked, i) {
            Some(p) => {
                i = p.at.end;
                out.push(p);
            }
            None => i += run(s, i, '`').max(1),
        }
    }
    out
}

fn span_at(s: &[char], masked: &[char], i: usize) -> Option<Span> {
    let span = |kind, end, words| Some(Span { kind, at: i..end, words });
    match s[i] {
        '`' => {
            let (end, words) = code_at(s, i)?;
            span(Kind::Code, end, words)
        }
        '[' | '!' => {
            let from = if s[i] == '[' { i } else { i + 1 };
            if s.get(from) != Some(&'[') {
                return None;
            }
            if from == i
                && let Some((end, words)) = token_at(s, i)
            {
                return span(Kind::Token, end, words);
            }
            if let Some(shut) = label_end(s, from)
                && s.get(shut + 1) == Some(&'(')
                && let Some(end) = dest_end(s, shut + 1)
            {
                return span(Kind::Link, end, from + 1..shut);
            }
            let end = open_token_at(s, from)?;
            span(Kind::Token, end, end..end)
        }
        ']' if s.get(i + 1) == Some(&'(') && names_scheme(s, i + 1) => {
            let end = dest_end(s, i + 1)?;
            span(Kind::Link, end, end..end)
        }
        '<' => {
            let (end, words) = autolink_at(s, i)?;
            span(Kind::Url, end, words)
        }
        'h' if i == 0 || !(word(s[i - 1]) || s[i - 1] == '/') => {
            let (end, words) = url_at(s, i)?;
            let dots = run(s, end, '.');
            if dots >= 3 {
                return span(Kind::CutUrl, end + dots, words);
            }
            span(if s[i..end].contains(&'\u{2026}') { Kind::CutUrl } else { Kind::Url }, end, words)
        }
        c @ ('*' | '_') => {
            let strong = strong_at(masked, i, c).filter(|&end| c == '_' || !power(s, i, end));
            match strong {
                Some(end) => span(Kind::Strong, end, i + 2..end - 2),
                None => {
                    let end = slant_at(masked, i, c)?;
                    span(Kind::Slant, end, i + 1..end - 1)
                }
            }
        }
        _ => None,
    }
}

fn fence_at(s: &[char], from: usize) -> Option<(usize, Range<usize>)> {
    let line = |at: usize| at + s[at..].iter().take_while(|&&c| c != '\n').count();
    let lead = |at: usize| at + s[at..].iter().take_while(|&&c| c == ' ' || c == '\t' || c == '>').count();
    let end = line(from);
    if end == s.len() {
        return None;
    }
    let mut i = lead(from);
    let digits = s[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let item = match s.get(i + digits) {
        Some('.' | ')') if (1..=9).contains(&digits) => digits + 1,
        Some('-' | '*' | '+') if digits == 0 => 1,
        _ => 0,
    };
    if item > 0 && s.get(i + item).is_some_and(|&c| c == ' ' || c == '\t') {
        i = lead(i + item);
    }
    let c = *s.get(i).filter(|c| matches!(c, '`' | '~'))?;
    let len = run(s, i, c);
    if len < 3 || (c == '`' && s[i + len..end].contains(&'`')) {
        return None;
    }
    let open = end + 1;
    let mut at = open;
    while at < s.len() {
        let end = line(at);
        let i = lead(at);
        let shuts = i < end && run(s, i, c) >= len && s[i + run(s, i, c)..end].iter().all(|&c| space(c));
        if shuts {
            return Some((i + run(s, i, c), open..at));
        }
        at = end + 1;
    }
    Some((s.len(), open..s.len()))
}

fn code_at(s: &[char], i: usize) -> Option<(usize, Range<usize>)> {
    let len = run(s, i, '`');
    if len > 3 {
        return None;
    }
    let from = i + len;
    let mut j = from;
    while j < s.len() && j - from <= CODE_MAX && s[j] != '\n' {
        if s[j] != '`' {
            j += 1;
            continue;
        }
        let shut = run(s, j, '`');
        if shut == len {
            let padded = j - from > 2 && s[from] == ' ' && s[j - 1] == ' ' && !s[from..j].iter().all(|&c| space(c));
            return Some((j + len, if padded { from + 1..j - 1 } else { from..j }));
        }
        j += shut;
    }
    None
}

fn unbracketed(s: &[char], i: usize, max: usize) -> usize {
    s[i.min(s.len())..].iter().take(max).take_while(|c| !matches!(c, '[' | ']' | '\n')).count()
}

fn labeled_id(s: &[char], from: usize) -> Option<usize> {
    let mut i = from + unbracketed(s, from, LABEL_MAX);
    for n in 0..=8 {
        if s.get(i) != Some(&'[') {
            return (n > 0).then_some(i);
        }
        let shut = i + 1 + unbracketed(s, i + 1, LABEL_MAX);
        if s.get(shut) != Some(&']') {
            return (n > 0).then_some(i);
        }
        i = shut + 1 + unbracketed(s, shut + 1, LABEL_MAX);
    }
    None
}

fn token_kind(s: &[char], i: usize) -> Option<(String, usize)> {
    if !starts(s, i, "[[") {
        return None;
    }
    let kind: String = s[i + 2..].iter().take_while(|c| c.is_ascii_lowercase()).collect();
    let from = i + 2 + kind.len();
    (!kind.is_empty() && s.get(from) == Some(&':')).then_some((kind, from + 1))
}

fn token_at(s: &[char], i: usize) -> Option<(usize, Range<usize>)> {
    let (kind, from) = token_kind(s, i)?;
    let named = matches!(kind.as_str(), "ticket" | "worker");
    let plain = from + unbracketed(s, from, usize::MAX);
    let shut = Some(plain)
        .filter(|&at| starts(s, at, "]]"))
        .or_else(|| labeled_id(s, from).filter(|&at| named && starts(s, at, "]]")))?;
    if s[from..shut].iter().all(|&c| space(c)) {
        return None;
    }
    Some((shut + 2, if named { from..shut } else { shut..shut }))
}

fn open_token_at(s: &[char], i: usize) -> Option<usize> {
    let (kind, from) = token_kind(s, i)?;
    if !TOKEN_KINDS.contains(&kind.as_str()) {
        return None;
    }
    let lone = |at: usize| at > from && s.get(at) == Some(&']') && s.get(at + 1) != Some(&']');
    let plain = from + unbracketed(s, from, LABEL_MAX);
    if lone(plain) {
        return Some(plain + 1);
    }
    if matches!(kind.as_str(), "ticket" | "worker")
        && let Some(at) = labeled_id(s, from).filter(|&at| lone(at))
    {
        return Some(at + 1);
    }
    let bare =
        s[from..].iter().take(LABEL_MAX).take_while(|&&c| !space(c) && !matches!(c, '[' | ']' | '*' | '`')).count();
    (bare > 0).then_some(from + bare)
}

fn label_end(s: &[char], from: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = from;
    while i < s.len() && i - from <= LABEL_MAX + 1 {
        match s[i] {
            '\n' if s.get(i + 1) == Some(&'\n') => return None,
            '`' => {
                let shut = s[i + 1..].iter().take(LABEL_MAX).position(|&c| c == '`').map(|n| i + 1 + n);
                if let Some(shut) = shut.filter(|at| at - from <= LABEL_MAX) {
                    i = shut;
                }
            }
            '[' => {
                depth += 1;
                if depth > LABEL_DEPTH {
                    return None;
                }
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn spaces(s: &[char], i: usize) -> usize {
    s[i.min(s.len())..].iter().take(8).take_while(|&&c| space(c)).count()
}

fn whole_dest(s: &[char], from: usize) -> Option<usize> {
    let mut i = from + 1 + spaces(s, from + 1);
    if s.get(i) == Some(&'<') {
        let inner = s[i + 1..].iter().take(DEST_MAX).take_while(|c| !matches!(c, '<' | '>' | '\n')).count();
        i += 1 + inner;
        if s.get(i) != Some(&'>') {
            return None;
        }
        i += 1;
    } else {
        let bare = |c: char| !space(c) && !matches!(c, '<' | '>' | '(' | ')');
        for _ in 0..DEST_MAX {
            match s.get(i) {
                Some(&c) if bare(c) => i += 1,
                Some('(') => {
                    let shut = i + 1 + s[i + 1..].iter().take(LABEL_MAX).take_while(|&&c| bare(c)).count();
                    if s.get(shut) != Some(&')') {
                        return None;
                    }
                    i = shut + 1;
                }
                _ => break,
            }
        }
    }
    let shut = |at: usize| Some(at + spaces(s, at)).filter(|&at| s.get(at) == Some(&')')).map(|at| at + 1);
    let title = i + spaces(s, i);
    let quoted = |open: char| {
        let (close, bars): (char, &[char]) = match open {
            '"' => ('"', &['"', '\n']),
            '\'' => ('\'', &['\'', '\n']),
            '(' => (')', &['(', ')', '\n']),
            _ => return None,
        };
        let at = title + 1 + s[title + 1..].iter().take(LABEL_MAX).take_while(|c| !bars.contains(c)).count();
        (s.get(at) == Some(&close)).then_some(at + 1)
    };
    let titled = (title > i).then(|| s.get(title).copied().and_then(quoted)).flatten();
    titled.and_then(shut).or_else(|| shut(i))
}

fn names_scheme(s: &[char], from: usize) -> bool {
    let mut i = from + 1 + spaces(s, from + 1);
    i += usize::from(s.get(i) == Some(&'<'));
    if !s.get(i).is_some_and(char::is_ascii_alphabetic) {
        return false;
    }
    let rest = |c: &&char| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-');
    i += 1 + s[i + 1..].iter().take(30).take_while(rest).count();
    s.get(i) == Some(&':') && s.get(i + 1).is_some_and(|&c| !space(c) && c != ')')
}

fn dest_end(s: &[char], from: usize) -> Option<usize> {
    if let Some(end) = whole_dest(s, from) {
        return Some(end);
    }
    if !names_scheme(s, from) {
        return None;
    }
    let mut depth = 0;
    let mut named = false;
    for (i, &c) in s.iter().enumerate().skip(from).take(DEST_MAX + 1) {
        match c {
            '\n' => break,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            c if space(c) => {
                if named && depth == 1 {
                    return Some(i);
                }
            }
            '<' => {}
            _ => named = true,
        }
    }
    let first = from + 1 + s[from + 1..].iter().take_while(|&&c| space(c)).count();
    Some(first + s[first..].iter().take_while(|&&c| !space(c)).count())
}

fn scheme(s: &[char], i: usize) -> Option<usize> {
    ["https://", "http://"].iter().find(|p| starts(s, i, p)).map(|p| i + p.len())
}

fn host(s: &[char], from: usize, end: usize) -> Range<usize> {
    from..from + s[from..end].iter().take_while(|&&c| c.is_alphanumeric() || matches!(c, '.' | '-')).count()
}

fn autolink_at(s: &[char], i: usize) -> Option<(usize, Range<usize>)> {
    let from = scheme(s, i + 1)?;
    let end = from + s[from..].iter().take(URL_MAX).take_while(|&&c| !space(c) && c != '<' && c != '>').count();
    (end > from && s.get(end) == Some(&'>')).then(|| (end + 1, host(s, from, end)))
}

fn url_at(s: &[char], i: usize) -> Option<(usize, Range<usize>)> {
    let from = scheme(s, i)?;
    let mut end = i + s[i..].iter().take(URL_MAX).take_while(|&&c| !space(c) && c != '<' && c != '>').count();
    let open = s[i..end].iter().filter(|&&c| c == '(').count();
    let mut close = s[i..end].iter().filter(|&&c| c == ')').count();
    while end > from {
        match s[end - 1] {
            ')' if open >= close => break,
            ')' => close -= 1,
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '*' | ']' => {}
            _ => break,
        }
        end -= 1;
    }
    Some((end, host(s, from, end)))
}

/// `s` with what a mark inside cannot open or close hidden: code, link targets and ref tokens.
fn mask(s: &[char]) -> Vec<char> {
    let mut out = s.to_vec();
    let mut i = 0;
    while i < s.len() {
        let hidden = match s[i] {
            '`' => {
                let len = run(s, i, '`');
                match code_at(s, i) {
                    Some((end, _)) => {
                        out[i + len..end - len].fill('x');
                        i = end;
                    }
                    None => i += len,
                }
                continue;
            }
            ']' if s.get(i + 1) == Some(&'(') => {
                dest_end(s, i + 1).map(|end| i + 2..if s[end - 1] == ')' { end - 1 } else { end })
            }
            '<' => autolink_at(s, i).map(|(end, _)| i + 1..end - 1),
            '[' if s.get(i + 1) == Some(&'[') => match token_at(s, i) {
                Some((end, _)) => Some(i + 2..end - 1),
                None => open_token_at(s, i).filter(|&end| s[end - 1] == ']').map(|end| i + 2..end - 1),
            },
            _ => None,
        };
        match hidden.filter(|r| r.start < r.end) {
            Some(r) => {
                i = r.end;
                out[r].fill('x');
            }
            None => i += 1,
        }
    }
    out
}

fn closes(m: &[char], at: usize, bars: impl Fn(char) -> bool) -> bool {
    let next = m.get(at).copied();
    let joined = matches!(next, Some('.' | '/' | '-')) && m.get(at + 1).is_some_and(|&c| word(c));
    !(next.is_some_and(bars) || joined)
}

fn strong_at(m: &[char], i: usize, c: char) -> Option<usize> {
    let from = i + 2;
    if m.get(i + 1) != Some(&c) || m.get(from).is_none_or(|&x| space(x)) {
        return None;
    }
    let prev = i.checked_sub(1).map(|p| m[p]);
    let opens = if c == '*' {
        (prev != Some('/') || word(m[from])) && !starts(m, from, "/*")
    } else {
        m[from] != '_' && !prev.is_some_and(|p| word(p) || matches!(p, '/' | '\\' | '.' | '-'))
    };
    if !opens {
        return None;
    }
    for j in from + 1..m.len().min(from + STRONG_MAX + 1) {
        let last = m[j - 1];
        if last == '\n' {
            return None;
        }
        let shut = m[j] == c && m.get(j + 1) == Some(&c) && !space(last);
        let done = shut
            && if c == '*' {
                m.get(j + 2) != Some(&'*')
            } else {
                last != '_' && closes(m, j + 2, |x| word(x) || x == '(')
            };
        if done {
            return Some(j + 2);
        }
    }
    None
}

fn power(s: &[char], i: usize, end: usize) -> bool {
    let inner = &s[i + 2..end - 2];
    let spaced = inner.windows(3).any(|w| space(w[0]) && w[1] == '*' && w[2] == '*');
    let sum = inner.first().is_some_and(char::is_ascii_digit) || inner.iter().any(|&c| space(c));
    i > 0 && word(s[i - 1]) && (spaced || (sum && s.get(end).is_some_and(|&c| word(c))))
}

fn slant_at(m: &[char], i: usize, c: char) -> Option<usize> {
    let barred = |p: char| word(p) || matches!(p, '*' | '/' | '\\') || (c == '_' && matches!(p, '.' | '-'));
    let from = i + 1;
    let first = *m.get(from)?;
    let opens = !(space(first) || first == c || ".,;:!?)]/\\".contains(first));
    if !opens || i > 0 && barred(m[i - 1]) {
        return None;
    }
    let mut p = from;
    for n in 0..=SLANT_UNITS {
        let x = *m.get(p)?;
        if n > 0 && x == c && !(space(m[p - 1]) || matches!(m[p - 1], '(' | '[')) {
            let bars = |x: char| word(x) || x == if c == '*' { '*' } else { '(' };
            if closes(m, p + 1, bars) {
                return Some(p + 1);
            }
        }
        let within =
            |from: usize, bar: char| from + m[from..].iter().take(200).take_while(|&&x| x != bar && x != '\n').count();
        p = match x {
            '\n' => return None,
            '`' => Some(within(p + 1, '`')).filter(|&at| m.get(at) == Some(&'`'))? + 1,
            x if x == c => {
                let len = run(m, p, c);
                let beside = |at: usize| m.get(at).is_some_and(|x| x.is_alphanumeric());
                if c == '_' && beside(p - 1) && beside(p + len) {
                    p + len
                } else {
                    let pair = [c, c];
                    let shut = within((p + 2).min(m.len()), c);
                    if len < 2 || shut == p + 2 || !m[shut..].starts_with(&pair) {
                        return None;
                    }
                    shut + 2
                }
            }
            _ => p + 1,
        };
    }
    None
}
