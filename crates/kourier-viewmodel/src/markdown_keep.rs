//! What an edit keeps of the ranges its Markdown prefill could not say (X3).
//!
//! The composer of the VS Code front-end edits an own message as Markdown
//! ([`markdown_in::to_markdown`]). A range the writer cannot say (a spoiler beside a letter, a
//! bold inside a word, a range on a line that stays indented code, a kind the chat does not
//! carry …) is not in that Markdown, and the person does not see it. Saving the prefill
//! unchanged sends nothing; but a save that changes something ELSE would send the message
//! without that range: for a spoiler, the hidden text shown to everyone.
//!
//! [`with_lost_ranges_of`] puts each such range back where the text it covers is unchanged.
//! The lost ranges are those of the prefill's shown form ([`markdown_in::prefill_form`]: the
//! mentions as `@Name`) that reading the prefill back does not give, compared as they look
//! ([`markdown_in::joined`]: edges without white space, touching ranges of a kind as one; a
//! range the read-back covers only in part loses the rest). The typed text is lined up with the
//! prefill's body by their common start and end ([`common_ends`]), as
//! [`markdown_in::with_mentions_of`] lines it up: a lost range wholly in the common start keeps
//! its offsets, one wholly in the common end moves with the change in length, and one that
//! touches the changed middle is not put back. What a typed range of the same kind already
//! covers is not added again.
//!
//! It runs BEFORE [`markdown_in::with_mentions_of`]: both line the typed text up with the shown
//! form, where a mention is its `@Name` label; once the mentions are back, a label is one
//! U+FFFC and the offsets after it no longer match the shown form.

use std::ops::Range;

use kourier_model::text::validate_range;
use kourier_model::{RangeKind, Text, TextRange};

use crate::markdown_in::{self, Allow};
use crate::names::Names;

/// The common start and end of `s` and `t`, in bytes, each at a character edge in both, and
/// together no longer than the shorter of the two.
pub(crate) fn common_ends(s: &str, t: &str) -> (usize, usize) {
    let mut pre = s.bytes().zip(t.bytes()).take_while(|(a, b)| a == b).count();
    while !(s.is_char_boundary(pre) && t.is_char_boundary(pre)) {
        pre -= 1;
    }
    let room = s.len().min(t.len()) - pre;
    let mut suf = s
        .bytes()
        .rev()
        .zip(t.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !(s.is_char_boundary(s.len() - suf) && t.is_char_boundary(t.len() - suf)) {
        suf -= 1;
    }
    (pre, suf)
}

/// The prefill's body (the shown form without its white space at the end: what reading the
/// prefill gives) and the ranges of `original` its `markdown` does not carry, in that body,
/// sorted. `markdown` is what [`markdown_in::to_markdown`] wrote of `original` with `names` for
/// a chat that carries `allow`.
pub(crate) fn lost_ranges(
    original: &Text,
    markdown: &str,
    names: &dyn Names,
    allow: Allow,
) -> (String, Vec<TextRange>) {
    let shown = markdown_in::prefill_form(original, names).0;
    let base = shown.body.trim_end().to_owned();
    // The shown ranges inside that body (a range in the white space at the end is cut there).
    let ranges = shown
        .ranges
        .iter()
        .filter(|r| validate_range(&shown.body, r).is_ok())
        .filter(|r| (r.start as usize) < base.len())
        .map(|r| {
            let end = (r.start + r.len).min(base.len() as u32);
            TextRange {
                start: r.start,
                len: end - r.start,
                kind: r.kind.clone(),
            }
        })
        .collect();
    let shown = markdown_in::joined(Text {
        body: base.clone(),
        ranges,
    });
    // The writer's Markdown always reads back as this body. Should it not, nothing of it counts
    // as carried, so every range is kept where the text is unchanged.
    let carried = match markdown_in::parse(markdown, allow) {
        Some(read) if read.body == base => markdown_in::joined(read).ranges,
        _ => Vec::new(),
    };
    let mut lost = Vec::new();
    for r in &shown.ranges {
        if matches!(r.kind, RangeKind::Mention(_) | RangeKind::MentionAll) {
            continue;
        }
        let start = r.start as usize;
        let cut = carried
            .iter()
            .filter(|c| c.kind == r.kind)
            .map(|c| c.start as usize..(c.start + c.len) as usize);
        for piece in minus(start..start + r.len as usize, cut) {
            if let Some(p) = trimmed(&base, piece, &r.kind) {
                lost.push(TextRange {
                    start: p.start as u32,
                    len: (p.end - p.start) as u32,
                    kind: r.kind.clone(),
                });
            }
        }
    }
    markdown_in::sort_ranges(&mut lost);
    (base, lost)
}

/// Whether the prefill `markdown` of `original` lost a spoiler: hidden text the person cannot
/// see in the composer ([`lost_ranges`]).
pub fn hides_lost(original: &Text, markdown: &str, names: &dyn Names, allow: Allow) -> bool {
    lost_ranges(original, markdown, names, allow)
        .1
        .iter()
        .any(|r| r.kind == RangeKind::Spoiler)
}

/// `typed` (what reading the saved Markdown gave, mentions still `@Name`) with the ranges of
/// `original` that its prefill `markdown` lost put back where the text they cover is unchanged
/// (the module's rules). `names` and `allow` are those the prefill was written with. Every
/// kind but mentions; the ranges stay sorted, each one valid in the body.
pub fn with_lost_ranges_of(
    typed: Text,
    original: &Text,
    markdown: &str,
    names: &dyn Names,
    allow: Allow,
) -> Text {
    let (base, lost) = lost_ranges(original, markdown, names, allow);
    if lost.is_empty() {
        return typed;
    }
    let (s, t) = (base.as_str(), typed.body.as_str());
    let (pre, suf) = common_ends(s, t);
    let tail = s.len() - suf;
    let mut kept = Vec::new();
    for r in &lost {
        let (a, b) = (r.start as usize, (r.start + r.len) as usize);
        let (a, b) = if b <= pre {
            (a, b)
        } else if a >= tail {
            // `a >= s.len() - suf` and `suf <= t.len()`: no underflow.
            (a + t.len() - s.len(), b + t.len() - s.len())
        } else {
            continue;
        };
        let typed_same = typed
            .ranges
            .iter()
            .filter(|x| x.kind == r.kind)
            .map(|x| x.start as usize..(x.start + x.len) as usize);
        for piece in minus(a..b, typed_same) {
            if let Some(p) = trimmed(t, piece, &r.kind) {
                kept.push(TextRange {
                    start: p.start as u32,
                    len: (p.end - p.start) as u32,
                    kind: r.kind.clone(),
                });
            }
        }
    }
    if kept.is_empty() {
        return typed;
    }
    let mut out = typed;
    for r in kept {
        if validate_range(&out.body, &r).is_ok() {
            out.ranges.push(r);
        }
    }
    markdown_in::sort_ranges(&mut out.ranges);
    out
}

/// `from` without what `cut` covers, in order.
fn minus(from: Range<usize>, cut: impl Iterator<Item = Range<usize>>) -> Vec<Range<usize>> {
    let mut cuts: Vec<Range<usize>> = cut
        .filter(|c| c.start < from.end && c.end > from.start)
        .collect();
    cuts.sort_by_key(|c| c.start);
    let mut out = Vec::new();
    let mut at = from.start;
    for c in cuts {
        if c.start > at {
            out.push(at..c.start);
        }
        at = at.max(c.end);
        if at >= from.end {
            return out;
        }
    }
    if at < from.end {
        out.push(at..from.end);
    }
    out
}

/// `r` of `body` as a range of `kind` looks: without white space at its edges (but monospace);
/// `None` when nothing is left.
fn trimmed(body: &str, r: Range<usize>, kind: &RangeKind) -> Option<Range<usize>> {
    let seg = body.get(r.clone())?;
    if *kind == RangeKind::Mono {
        return (!seg.is_empty()).then_some(r);
    }
    let start = r.start + (seg.len() - seg.trim_start().len());
    let end = r.end - (seg.len() - seg.trim_end().len());
    (start < end).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown_in::{parse, to_markdown, with_mentions_of};
    use crate::names::NameMap;
    use kourier_model::UserId;
    use kourier_model::text::MENTION_PLACEHOLDER as P;

    fn range(start: usize, len: usize, kind: RangeKind) -> TextRange {
        TextRange {
            start: start as u32,
            len: len as u32,
            kind,
        }
    }

    fn text(body: &str, ranges: Vec<TextRange>) -> Text {
        Text {
            body: body.to_owned(),
            ranges,
        }
    }

    /// The ranges of `t` as (covered text, kind), for a readable failure (Text's Debug hides
    /// the body, Link's the address).
    fn parts(t: &Text) -> Vec<(String, String)> {
        t.ranges
            .iter()
            .map(|r| {
                let kind = match &r.kind {
                    RangeKind::Link(url) => format!("Link({url})"),
                    RangeKind::Mention(_) => "Mention".to_owned(),
                    k => format!("{k:?}"),
                };
                (
                    t.body
                        .get(r.start as usize..(r.start + r.len) as usize)
                        .unwrap_or("<bad>")
                        .to_owned(),
                    kind,
                )
            })
            .collect()
    }

    fn part(covered: &str, kind: &str) -> (String, String) {
        (covered.to_owned(), kind.to_owned())
    }

    /// The prefill of `original`, and the save of `typed` (Markdown) with what it lost kept.
    fn save(original: &Text, allow: Allow, typed: &str) -> (String, Text) {
        let names = NameMap::new();
        let md = to_markdown(original, &names, allow).trim_end().to_owned();
        let typed = parse(typed, allow).expect("a text");
        let out = with_lost_ranges_of(typed, original, &md, &names, allow);
        (md, out)
    }

    fn pin() -> Text {
        // "PIN||1234||" from our phone: the spoiler directly after letters.
        text("PIN1234", vec![range(3, 4, RangeKind::Spoiler)])
    }

    #[test]
    fn keep_spoiler_beside_a_letter_survives_an_edit_after_it() {
        let (md, out) = save(&pin(), Allow::ALL, "PIN1234 ok");
        assert_eq!(md, "PIN1234", "the writer cannot say this spoiler");
        assert_eq!(out.body, "PIN1234 ok");
        assert_eq!(parts(&out), vec![part("1234", "Spoiler")]);
    }

    #[test]
    fn keep_spoiler_moves_with_an_edit_before_it() {
        let (_, out) = save(&pin(), Allow::ALL, "My PIN1234");
        assert_eq!(parts(&out), vec![part("1234", "Spoiler")]);
        assert_eq!(out.ranges[0].start, 6);
    }

    #[test]
    fn keep_spoiler_edited_inside_is_not_put_back() {
        let (_, out) = save(&pin(), Allow::ALL, "PIN12x34");
        assert!(out.ranges.is_empty(), "{:?}", parts(&out));
        // Nor one whose text was removed, nor one whose first character was changed.
        let (_, out) = save(&pin(), Allow::ALL, "PIN");
        assert!(out.ranges.is_empty(), "{:?}", parts(&out));
        let (_, out) = save(&pin(), Allow::ALL, "PIN0234");
        assert!(out.ranges.is_empty(), "{:?}", parts(&out));
        // A change right beside it leaves its text as it was: it stays.
        let (_, out) = save(&pin(), Allow::ALL, "PIX1234");
        assert_eq!(parts(&out), vec![part("1234", "Spoiler")]);
    }

    #[test]
    fn keep_hides_lost_names_a_lost_spoiler_only() {
        let names = NameMap::new();
        let md = to_markdown(&pin(), &names, Allow::ALL);
        assert!(hides_lost(&pin(), &md, &names, Allow::ALL));
        // A spoiler the writer says is not lost.
        let said = text("PIN 1234", vec![range(4, 4, RangeKind::Spoiler)]);
        let md = to_markdown(&said, &names, Allow::ALL);
        assert_eq!(md, "PIN ||1234||");
        assert!(!hides_lost(&said, &md, &names, Allow::ALL));
        // A lost bold is no hidden text.
        let bold = text("abcdef", vec![range(2, 2, RangeKind::Bold)]);
        let md = to_markdown(&bold, &names, Allow::ALL);
        assert!(!hides_lost(&bold, &md, &names, Allow::ALL));
        assert_eq!(lost_ranges(&bold, &md, &names, Allow::ALL).1.len(), 1);
        // A chat that does not carry spoilers loses every one.
        let md = to_markdown(&said, &names, Allow::NONE);
        assert!(hides_lost(&said, &md, &names, Allow::NONE));
    }

    #[test]
    fn keep_every_kind() {
        // A chat whose features are not known yet: the prefill says no range at all.
        let body = "one two three four five six";
        let at = |w: &str| body.find(w).expect("word");
        let original = text(
            body,
            vec![
                range(at("one"), 3, RangeKind::Bold),
                range(at("two"), 3, RangeKind::Italic),
                range(at("three"), 5, RangeKind::Strike),
                range(at("four"), 4, RangeKind::Spoiler),
                range(at("five"), 4, RangeKind::Mono),
                range(at("six"), 3, RangeKind::Link("https://x.y/".to_owned())),
            ],
        );
        let (md, out) = save(&original, Allow::NONE, "one two three four five six!");
        assert_eq!(md, body);
        assert_eq!(
            parts(&out),
            vec![
                part("one", "Bold"),
                part("two", "Italic"),
                part("three", "Strike"),
                part("four", "Spoiler"),
                part("five", "Mono"),
                part("six", "Link(https://x.y/)"),
            ]
        );
        // Inside words, with every kind carried: what the writer cannot say is kept too.
        let original = text(
            "abcdef ghijkl",
            vec![range(2, 2, RangeKind::Bold), range(9, 2, RangeKind::Strike)],
        );
        let (md, out) = save(&original, Allow::ALL, "abcdef ghijkl.");
        assert_eq!(md, "abcdef ghijkl");
        assert_eq!(parts(&out), vec![part("cd", "Bold"), part("ij", "Strike")]);
    }

    #[test]
    fn keep_adds_no_range_a_typed_one_already_covers() {
        // The person made the whole word a spoiler: the lost one inside it is not added again.
        let (_, out) = save(&pin(), Allow::ALL, "||PIN1234|| ok");
        assert_eq!(parts(&out), vec![part("PIN1234", "Spoiler")]);
        // A typed range covering a part: only the rest is added.
        let names = NameMap::new();
        let md = to_markdown(&pin(), &names, Allow::ALL);
        let typed = text("PIN1234 ok", vec![range(0, 5, RangeKind::Spoiler)]);
        let out = with_lost_ranges_of(typed, &pin(), &md, &names, Allow::ALL);
        assert_eq!(
            parts(&out),
            vec![part("PIN12", "Spoiler"), part("34", "Spoiler")]
        );
    }

    #[test]
    fn keep_leaves_a_text_without_lost_ranges_as_typed() {
        let original = text("bold x", vec![range(0, 4, RangeKind::Bold)]);
        let names = NameMap::new();
        let md = to_markdown(&original, &names, Allow::ALL);
        assert_eq!(md, "**bold** x");
        assert!(lost_ranges(&original, &md, &names, Allow::ALL).1.is_empty());
        // The person took the bold away: it stays away.
        let typed = parse("bold x!", Allow::ALL).expect("a text");
        let out = with_lost_ranges_of(typed.clone(), &original, &md, &names, Allow::ALL);
        assert_eq!(out, typed);
    }

    #[test]
    fn keep_a_range_on_two_lines_loses_only_the_part_the_writer_lost() {
        // Line 1's part is said; line 2's part ends beside a letter and is lost.
        let body = "a 1234\n5678PIN";
        let original = text(body, vec![range(2, 9, RangeKind::Spoiler)]);
        let names = NameMap::new();
        let md = to_markdown(&original, &names, Allow::ALL);
        assert_eq!(md, "a ||1234||\n5678PIN");
        let (_, lost) = lost_ranges(&original, &md, &names, Allow::ALL);
        assert_eq!(parts(&text(body, lost)), vec![part("5678", "Spoiler")]);
        let (_, out) = save(&original, Allow::ALL, "a ||1234||\n5678PIN ok");
        assert_eq!(
            parts(&out),
            vec![part("1234", "Spoiler"), part("5678", "Spoiler")]
        );
    }

    #[test]
    fn keep_runs_before_the_mentions_are_put_back() {
        let ari = UserId::from_parts("signal", "u1").expect("an id");
        let mut names = NameMap::new();
        names.insert(ari.clone(), "Ari");
        // "@Ari, PIN||1234||": a mention before a lost spoiler (its label is longer than U+FFFC).
        let body = format!("{P}, PIN1234");
        let original = text(
            &body,
            vec![
                range(0, P.len_utf8(), RangeKind::Mention(ari.clone())),
                range(body.find("1234").expect("pin"), 4, RangeKind::Spoiler),
            ],
        );
        let md = to_markdown(&original, &names, Allow::ALL);
        assert_eq!(md, "@Ari, PIN1234");
        let typed = parse("@Ari, PIN1234 ok", Allow::ALL).expect("a text");
        let kept = with_lost_ranges_of(typed, &original, &md, &names, Allow::ALL);
        let out = with_mentions_of(kept, &original, &names);
        assert_eq!(out.body, format!("{P}, PIN1234 ok"));
        assert_eq!(
            parts(&out),
            vec![part(&P.to_string(), "Mention"), part("1234", "Spoiler")]
        );
        // The other order lines the typed text up wrongly: the spoiler is gone.
        let typed = parse("@Ari, PIN1234 ok", Allow::ALL).expect("a text");
        let mentioned = with_mentions_of(typed, &original, &names);
        let late = with_lost_ranges_of(mentioned, &original, &md, &names, Allow::ALL);
        assert!(!late.ranges.iter().any(|r| r.kind == RangeKind::Spoiler));
    }

    #[test]
    fn keep_common_ends_stay_on_character_edges() {
        // "é" and "è" share their first byte.
        assert_eq!(common_ends("aé", "aè"), (1, 0));
        assert_eq!(common_ends("éa", "èa"), (0, 1));
        assert_eq!(common_ends("aaa", "aa"), (2, 0));
        assert_eq!(common_ends("", "x"), (0, 0));
        let original = text("éé1234", vec![range(4, 4, RangeKind::Spoiler)]);
        let (_, out) = save(&original, Allow::ALL, "èé1234");
        assert_eq!(parts(&out), vec![part("1234", "Spoiler")]);
    }

    /// A small generator of our own (no new crate): xorshift.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    #[test]
    fn keep_property_kept_ranges_cover_unchanged_text() {
        const CHARS: &[&str] = &["a", "b", "1", " ", "\n", "é", "*", "|", "_", "`", "x"];
        let kinds = [
            RangeKind::Bold,
            RangeKind::Italic,
            RangeKind::Strike,
            RangeKind::Spoiler,
            RangeKind::Mono,
            RangeKind::Link("https://x.y/".to_owned()),
        ];
        let names = NameMap::new();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for n in 0..400 {
            let len = 1 + rng.below(16);
            let body: String = (0..len).map(|_| CHARS[rng.below(CHARS.len())]).collect();
            let edges: Vec<usize> = body
                .char_indices()
                .map(|(i, _)| i)
                .chain([body.len()])
                .collect();
            let mut ranges = Vec::new();
            for _ in 0..rng.below(4) {
                let i = rng.below(edges.len() - 1);
                let j = i + 1 + rng.below(edges.len() - 1 - i);
                let (a, b) = (edges[i], edges[j]);
                ranges.push(range(a, b - a, kinds[rng.below(kinds.len())].clone()));
            }
            let original = text(&body, ranges);
            let allow = if n % 2 == 0 { Allow::ALL } else { Allow::NONE };
            let md = to_markdown(&original, &names, allow).trim_end().to_owned();
            let (base, lost) = lost_ranges(&original, &md, &names, allow);
            // The prefill unchanged but for an addition at its end or its start.
            let typed_md = if n % 3 == 0 {
                format!("zz {md}")
            } else {
                format!("{md} zz")
            };
            let Some(typed) = parse(&typed_md, allow) else {
                continue;
            };
            let out = with_lost_ranges_of(typed.clone(), &original, &md, &names, allow);
            // Valid and sorted, the typed ranges all there, nothing twice.
            for r in &out.ranges {
                assert!(validate_range(&out.body, r).is_ok(), "case {n}");
            }
            let mut sorted = out.ranges.clone();
            markdown_in::sort_ranges(&mut sorted);
            assert_eq!(sorted, out.ranges, "case {n}");
            for r in &typed.ranges {
                assert!(out.ranges.contains(r), "case {n}: a typed range went");
            }
            // Each added range covers, in the typed body, text a lost range covered in the
            // prefill's body.
            let (pre, suf) = common_ends(&base, &out.body);
            for r in out.ranges.iter().filter(|r| !typed.ranges.contains(r)) {
                let (a, b) = (r.start as usize, (r.start + r.len) as usize);
                let (sa, sb) = if b <= pre {
                    (a, b)
                } else {
                    assert!(
                        a >= out.body.len() - suf,
                        "case {n}: an added range in the middle"
                    );
                    (
                        a + base.len() - out.body.len(),
                        b + base.len() - out.body.len(),
                    )
                };
                assert_eq!(base[sa..sb], out.body[a..b], "case {n}");
                assert!(
                    lost.iter().any(|l| l.kind == r.kind
                        && l.start as usize <= sa
                        && sb <= (l.start + l.len) as usize),
                    "case {n}: an added range no lost range holds"
                );
            }
        }
    }
}
