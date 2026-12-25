//! Holds every Rust path that shortens board text to the rule in `docs/src/board-text.md`. These checks use their own
//! patterns rather than the helper's reading of Markdown, and `web/src/panes/markdownCuts.test.ts` puts the helper's
//! cuts through the board's parser.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use fancy_regex::Regex;
use serde_json::{Value, json};

use super::{LOOKAHEAD, clip, cut, find, fit, head, head_words, unbold, unlink};

const CUTS_FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/web/src/api/fixtures/markdown-cuts.json");
const TAIL: &str = " and then the rest of the message goes on for a while";

static CORPUS: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(include_str!("../../web/src/api/fixtures/markdown-corpus.json")).unwrap();
    let text = |c: &Value, key: &str| c[key].as_str().unwrap().to_string();
    v["cases"].as_array().unwrap().iter().map(|c| (text(c, "name"), text(c, "source"))).collect()
});

static WHOLE: LazyLock<[Regex; 5]> = LazyLock::new(|| {
    [
        r"(?<!`)(`{1,3})(?!`)(?:(?!`).|(?!(?<!`)\1(?!`))`)+(?<!`)\1(?!`)",
        r"\[\[[a-z]+:(?:[^\[\]]|\[[^\[\]]*\])+\]\]",
        r"!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]\((?:<[^<>]*>|[^\s()<>]|\([^\s()<>]*\))+(?: \x22[^\x22]*\x22)?\)",
        r"(?<!\w)\*\*(?=\S)(?:(?!\*\*).)+(?<=\S)\*\*",
        r"(?<![\w])__(?=\S)(?:(?!__).)+(?<=\S)__(?![\w])",
    ]
    .map(|p| Regex::new(p).unwrap())
});

static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://(?:[^\s<>()]|\([^\s<>()]*\))*").unwrap());

/// Whether a mark is left once every whole code span, ref token, link and bold run is gone.
fn broken(text: &str) -> bool {
    let mut left = WHOLE[0].replace_all(text, "\u{b7}").into_owned();
    loop {
        let next = WHOLE[1..].iter().fold(left.clone(), |t, p| p.replace_all(&t, "\u{b7}").into_owned());
        if next == left {
            break;
        }
        left = next;
    }
    ["`", "[[", "](", "**"].iter().any(|m| left.contains(m))
}

fn urls(text: &str) -> BTreeSet<String> {
    let end = |c: char| ".,;:!?'\"*_`)]".contains(c) || c == '\u{2026}';
    URL.find_iter(text).map(|m| m.unwrap().as_str().trim_end_matches(end).to_string()).collect()
}

fn check(name: &str, whole: bool, text: &str, out: &str, budget: usize) {
    assert!(out.chars().count() <= budget, "{name}: over {budget} characters\n{text}\n{out}");
    assert!(!(whole && broken(out)), "{name}: split\n{text}\n{out}");
    let known = urls(text);
    assert!(urls(out).iter().all(|u| known.contains(u)), "{name}: half a URL\n{text}\n{out}");
}

/// Runs each corpus case through `f`, which keeps `max` characters and may add `mark` more, with the limit falling at
/// every place in the case.
pub(crate) fn every_cut<F: Fn(&str) -> String>(max: usize, mark: usize, f: F) {
    let mut checked = 0;
    let words = "merge the export job once its checks pass ".repeat(max / 40 + 2);
    for (name, source) in CORPUS.iter() {
        let (len, whole) = (source.chars().count(), !broken(source));
        let mut longest = 0;
        for lead in max.saturating_sub(len)..=max {
            let text = format!("{}{source}{TAIL}", &words[words.len() - lead..]);
            let out = f(&text);
            longest = longest.max(out.chars().count());
            check(name, whole, &text, &out, max + mark);
        }
        checked += usize::from(longest * 2 > max);
    }
    assert!(checked > 65, "only {checked} cases left text to check");
}

#[test]
fn the_checks_tell_whole_markdown_from_split() {
    let whole = "**Merge** [[pr:acme/widgets#81]] with ``a ` b``, [the [export]](https://acme.example/a_(b)) `[[x`";
    assert!(!broken(whole));
    for split in ["Run `cargo te...", "See [[pr:acme/wid...", "Read [a](https://acme.exam...", "is **ready to..."] {
        assert!(broken(split), "{split}");
    }
    assert!(CORPUS.iter().filter(|(_, s)| !broken(s)).count() > 45);
}

#[test]
fn every_way_to_shorten_keeps_markdown_whole() {
    for max in [40, 120, 400] {
        every_cut(max, 3, |s| cut(s, max));
        every_cut(max, 0, |s| fit(s, max));
        every_cut(max, 0, |s| clip(s, max));
        every_cut(max, 0, |s| head(s, max));
        every_cut(max, 0, |s| head_words(s, max));
    }
}

#[test]
fn nested_and_damaged_markdown_stays_whole_at_every_length() {
    let cases: Vec<&String> = CORPUS.iter().map(|(_, s)| s).filter(|s| s.len() < 100).collect();
    let nested = cases.iter().enumerate().flat_map(|(i, a)| {
        let b = cases[(i * 7 + 3) % cases.len()];
        let whole = !broken(a) && !broken(b);
        let free = whole && !a.contains('*');
        [
            (whole, format!("{a}, {b}")),
            (free, format!("**{a}** {b}")),
            (whole, format!("[{a}](https://acme.example/two) {b}")),
            (free, format!("*{a}* {b}")),
            (free, format!("- **[{a}](https://acme.example/two)** {b}")),
        ]
    });
    for (whole, text) in nested {
        let whole = whole && !broken(&text);
        for max in 1..text.chars().count() {
            check("nested", whole, &text, &cut(&text, max), max + 3);
        }
    }
    let everything = &CORPUS.iter().find(|(name, _)| name == "everything at once").unwrap().1;
    for gone in 0..everything.len() {
        let text = format!("{}{}", &everything[..gone], &everything[gone + 1..]);
        let whole = !broken(&text);
        for max in 1..text.len() {
            check("damaged", whole, &text, &cut(&text, max), max + 3);
        }
    }
}

#[test]
fn the_board_reads_the_same_cuts() {
    let cuts = |source: &str| -> Value {
        (1..source.chars().count())
            .map(|max| {
                let out = cut(source, max);
                match out.strip_suffix("...").filter(|kept| source.starts_with(kept)) {
                    Some(kept) if !kept.ends_with(' ') => json!(kept.encode_utf16().count()),
                    _ => json!(out),
                }
            })
            .collect()
    };
    let lines: Vec<String> = CORPUS.iter().map(|(name, s)| format!("  {}: {}", json!(name), cuts(s))).collect();
    let text = format!("{{\n{}\n}}\n", lines.join(",\n"));
    if std::env::var_os("INSPAN_WRITE_BINDINGS").is_some() {
        std::fs::write(CUTS_FIXTURE, &text).unwrap();
    } else {
        let want = std::fs::read_to_string(CUTS_FIXTURE).unwrap_or_default();
        assert!(
            want == text,
            "web/src/api/fixtures/markdown-cuts.json no longer matches markdown::cut; regenerate it with \
             `INSPAN_WRITE_BINDINGS=1 cargo test --lib the_board_reads_the_same_cuts`"
        );
    }
}

#[test]
fn a_cut_falls_back_to_the_words_when_a_construct_takes_most_of_the_room() {
    let cases = [
        ("See [the export guide](https://acme.example/export) first", 20, "See the export guide..."),
        ("**merge the export job first** then deploy", 16, "merge the export..."),
        ("Run `cargo test --locked` first", 14, "Run cargo test..."),
        ("[[ticket:widgets: Fix the export]] waits on you", 14, "widgets: Fix t..."),
        ("https://github.com/acme/widgets/pull/81 is ready", 20, "github.com..."),
        (
            "Merge the export job, then read [the guide](https://acme.example/two)",
            40,
            "Merge the export job, then read...",
        ),
        ("Merge https://github.com/acme/widgets/pull/81 now", 46, "Merge https://github.com/acme/widgets/pull/81 ..."),
        ("https://github.com/acme/widgets/pull/81 is ready", 39, "github.com..."),
    ];
    for (text, max, want) in cases {
        assert_eq!(cut(text, max), want, "{text} at {max}");
    }
    assert_eq!(clip("Run `cargo test --locked` first", 14), "Run cargo\u{2026}");
}

#[test]
fn dots_at_the_cut_become_the_mark() {
    let cases = [
        ("See https://acme.example/a ... and the rest", 30, "See https://acme.example/a ..."),
        ("[a...](https://acme.example/very-long-url) and more", 10, "a..."),
        ("Done. Then the rest", 5, "Done..."),
        ("Wait.. then the rest", 6, "Wait..."),
        ("Wait\u{2026} then the rest", 5, "Wait..."),
    ];
    for (text, max, want) in cases {
        assert_eq!(cut(text, max), want, "{text} at {max}");
    }
}

#[test]
fn text_that_fits_stays_as_it_is() {
    for (_, source) in CORPUS.iter() {
        let len = source.chars().count();
        assert_eq!([cut(source, len), fit(source, len), head(source, len)], [source.as_str(); 3]);
    }
}

#[test]
fn a_long_run_of_unmatched_marks_is_cut_in_bounded_time() {
    let start = std::time::Instant::now();
    for bad in ["*a ", "](", "[[ticket:[", "`a", "**a ", "_a", "[x](http://a ", "((", "https://a(", "> ```\n"] {
        let text = bad.repeat(20_000);
        for max in [40, 400, 2000] {
            assert!(cut(&text, max).chars().count() <= max + 3);
        }
    }
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn a_mark_inside_a_construct_is_not_found_or_unwrapped() {
    let text = "Read [the guide. It helps](https://acme.example/a) or `a. b`. Then merge";
    assert_eq!(find(text, &[". "]), text.find(". Then"));
    assert_eq!(find("**Is it? Yes** ok", &["? "]), None);
    assert_eq!(find(&format!("{}[a. b](https://acme.example/a)", "x".repeat(LOOKAHEAD)), &[". "]), None);
    assert_eq!(
        unbold("**Fix** `**kwargs**` in **[a](https://acme.example/a__b)**"),
        "Fix `**kwargs**` in [a](https://acme.example/a__b)"
    );
    assert_eq!(
        unlink("Read **[the _guide_](https://acme.example/a_(b))** and `[a](b)`"),
        "Read **the _guide_** and `[a](b)`"
    );
}
