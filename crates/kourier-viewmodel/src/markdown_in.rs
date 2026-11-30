//! The composer's Markdown (X3): what a developer types in the VS Code front-end's message field
//! becomes a [`Text`] (a body and ranges), and a [`Text`] becomes Markdown again for editing.
//!
//! Reading ([`parse`]). `pulldown-cmark` finds WHERE the inline spans are in the source; the body
//! is then the SOURCE with only the inline markers cut out, so nothing is reflowed: line breaks,
//! list markers, `> ` quotes, `# ` headings, blank lines and spacing stay as typed.
//!
//! - `**x**` and `__x__` are bold, `*x*` and `_x_` italic, `~~x~~` strike (strikethrough is the only
//!   extension: no tables, footnotes, smart punctuation), `` `x` `` is mono with its content literal,
//!   `[text](https://…)` is `text` with a link range and `<https://…>` is the address with one.
//!   Only http and https make a link, and only to an address `richtext` draws as one
//!   (`richtext::allowed_href`: no user name, no empty host label, no character that hides in an
//!   address); any other address or scheme, a relative target, an image, a reference link or an
//!   e-mail autolink stays as typed.
//! - `||x||` is a spoiler: found by a pass of its own over the text that is not code. The opening
//!   `||` must not be followed, nor the closing one preceded, by white space (so `a || b` in
//!   code talk stays text), no letter or digit may stand right before the opening or right after
//!   the closing `||` (`x = a||b||c;` stays text), an escaped `|` is no part of a run of pipes, and
//!   no blank line may lie between them (a line of only quote markers is a blank line of a quote,
//!   each `>` at most three columns after the one before: `    >` is text).
//! - A bare `http(s)://` address outside code is protected from emphasis, escapes and spoilers
//!   (`…/requests/__init__.py` keeps its underscores) and gets NO link range. It starts after any
//!   character that is not a letter or digit (`>`, a quote, `||`, `[`), never inside a code span or
//!   block, a link destination, the text of a link the reader makes, an image or an autolink, and
//!   runs no further than the next of these (cmark-gfm takes those first). It ends as cmark-gfm's
//!   autolink ends: at white space or `<`, without trailing `?!.,:*_~'"`, a `;` (an `&name;` tail
//!   goes whole) or a `)` that nothing opened; two more of our own: a trailing `|`, so
//!   `||https://x.y||` is a spoiler over the address and `**see https://x.y**` stays bold over it,
//!   and a trailing backslash that escapes the next character (`\*https://x.y\*`): the last of an
//!   odd run only (`https://x.y\\` keeps both).
//! - Fenced and indented code blocks go as typed, fences and info string included, with NO range:
//!   WhatsApp shows ``` as its own monospace block, a Mono range would make its renderer write a
//!   backtick per line, and a Kourier receiver splits the fence into a code block with its language.
//! - A backslash escape outside code loses its backslash, but for the first escaped mark of a run
//!   of three or more backticks or tildes that, in the BODY as it will be (its white space at the
//!   end cut, a range there with it), would open a block a receiver
//!   keeps as code (a line split at `\n`, U+2028 and U+2029, after up to three columns or a list
//!   item's marker and a gap of one to four columns, a tab four; no mark of the run under a range
//!   a receiver draws: a style on the marks makes them text, but a link whose address `richtext`
//!   refuses, or one a spoiler takes the address from anywhere in the text, styles nothing; for
//!   backticks, no backtick or code in the rest of the line unless it ends in a closing run; no
//!   spoiler on the block's lines, up to its closing line (a run with only spaces after it, a
//!   `\r` before the end counting as the end) or the end; no opener inside a block the receiver
//!   opened: as `html.rs` `fence_open`,
//!   `fence_close` and `text_blocks` read it) and is not escaped mark by mark: it stays when the
//!   line then opens no block (`~~~\~` would still be a fence of three), so a receiver sees none
//!   (`\```py`, ``` ``\`py ```; `**\```**` keeps none, its run is bold, `\```a``` `` none, its run
//!   is cut to one, `` \`\``` `x` `` `` none, its rest holds a backtick, and `\```a ||b|| ````
//!   none, the receiver shows that block as text). An escaped list item's marker before such a
//!   run keeps its backslash the same way (`\- ~~~`), but not before a run escaped mark by mark
//!   (`\- \~\~\~` is `- ~~~`, the writer's form that escapes everything). Raw HTML is no
//!   markup: a `<` that does not start an `<http…>` autolink is hidden from the parser, so an HTML
//!   block cannot swallow the lines after it.
//! - ONE rule is not CommonMark's, and it covers emphasis, strike and spoilers, not code spans: a
//!   span whose opening marker follows a letter or digit, or whose closing marker precedes one
//!   (looking past the marker characters `*`, `_` and `~` around it, so `a***b***` makes no span),
//!   is no span (`2*3*4`, `a*b*c`, `snake_case_name` stay plain; CommonMark itself would make the
//!   first two italic). A code span follows CommonMark and may sit inside a word
//!   (``returns `Result`s here``: pulldown-cmark and GitHub agree); a network that cannot show
//!   that (WhatsApp leaves such a range out) simply shows it plain.
//! - A kind the chat cannot carry ([`Allow`]) is left as typed, markers included.
//!
//! Writing ([`to_markdown`], for the chat's [`Allow`]): the same subset, one line at a time (a range
//! never crosses a line end and never starts or ends on white space; touching ranges of one kind are
//! one; a crossing is closed and opened again after the white space), mentions written out as
//! `@Name`; checked by reading the result again, and written with more escaped when that differs
//! ([`to_markdown`] names the writings; the last, every punctuation mark escaped and no range,
//! always reads back as the body). What the reader sets aside as no text of its own (code spans
//! and blocks, link destinations, autolinks, bare addresses, a list item's marker, a thematic
//! break) is written as it is, with no escape, but a list item's marker that a range opens before
//! is escaped (`**\* a**`). A code block the reader finds is no block when a receiver would not
//! draw one with the ranges being written (a fence whose run is under a range a receiver draws or
//! whose line holds code after a backtick run, a fence whose block a spoiler on any of its lines
//! turns into text, a fence whose line opens no block in a receiver's one pass over the body (as
//! `html.rs` reads it, no line inside a block it opened, its closing line included, opens one), a
//! fence a receiver closes on an earlier line with a range on the lines after that close, which
//! it shows as text, an indented block in whose indent a code span starts or that a range reaches
//! from the quote's or list item's marker before it: no receiver draws an indented block), so its
//! ranges can be said (`` `~~~` opens a block ``, `||\`\`\`py x||`, `*>\t\tx*`). A range in
//! another indented block is said only by the writing that escapes every mark, and only where
//! that leaves its line text. A range that cannot be said in this subset (a bold, italic or strike
//! that starts or ends inside a word, looking past the marker characters left unescaped, a
//! spoiler beside a letter or digit, one with an edge inside a bare address, one over a code
//! block a receiver draws or a line that stays indented code with every mark escaped, a link
//! whose address is no web address or one `richtext` refuses, a link inside or across one already
//! kept, one of a kind the chat does not carry, a bold or italic whose punctuation edge stands beside a
//! character that is neither white space nor punctuation (CommonMark's flanking; a strike's end
//! too), the later of two crossings with no white space after the cut that a bold and an italic
//! make or that have a letter or digit beside it, a code span that starts on the white space a
//! reopen wrote first, a link whose repeated destinations (one per line) would pass
//! max(64 KiB, twice the body)) is lost, and no literal marker is written for it. When no writing
//! gives every piece back, the writer searches, privacy first: the pieces verified to read back
//! together grow by the spoilers first and then the other pieces, each in body order, a chunk at a
//! time; a chunk that does not read back is halved and a single piece that does not is lost. In
//! each of the two, the pieces only the last writing can say (in an indented block) come after the
//! others, as one and then one by one, and none once a kept piece stands on a line that writing
//! makes indented code. So a piece is never pushed out by one of a less important kind, nor by one
//! only the last writing can say (all up to a budget of bytes read that grows with the body: 1 MiB
//! and 256 bytes per body byte, at most 16 MiB; [`to_markdown`]). A writing gives back every piece
//! of its set or is not taken. So what it returns always reads back as the body with exactly the
//! pieces it kept, and a piece no rule above catches costs only itself. A link's address is written
//! so the parser reads the same address back (its `\` and an `&` that would start a character
//! reference escaped).

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

use kourier_model::text::{MENTION_PLACEHOLDER, validate_range};
use kourier_model::{ConversationFeatures, FormatKind, RangeKind, Text, TextRange};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::names::Names;

/// Which kinds of formatting the chat carries; the others stay as typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allow {
    /// `**bold**`.
    pub bold: bool,
    /// `*italic*`.
    pub italic: bool,
    /// `~~strike~~`.
    pub strike: bool,
    /// `||spoiler||`.
    pub spoiler: bool,
    /// `` `mono` ``.
    pub mono: bool,
    /// `[text](https://…)`.
    pub link: bool,
}

impl Allow {
    /// Every kind.
    pub const ALL: Self = Self {
        bold: true,
        italic: true,
        strike: true,
        spoiler: true,
        mono: true,
        link: true,
    };

    /// What `features` says the chat takes (a kind the network drops or rejects is not taken).
    pub fn of(features: &ConversationFeatures) -> Self {
        let takes = |k: FormatKind| features.format_support(k).is_usable();
        Self {
            bold: takes(FormatKind::Bold),
            italic: takes(FormatKind::Italic),
            strike: takes(FormatKind::Strike),
            spoiler: takes(FormatKind::Spoiler),
            mono: takes(FormatKind::Mono),
            link: takes(FormatKind::Link),
        }
    }

    /// Nothing: the text goes as typed.
    pub const NONE: Self = Self {
        bold: false,
        italic: false,
        strike: false,
        spoiler: false,
        mono: false,
        link: false,
    };
}

/// `raw` as the composer sends text: `\r\n` to `\n`, control characters (except newline and
/// tab) and U+FFFC dropped, trailing white space trimmed ([`crate::composer::outgoing_text`]).
fn clean(raw: &str) -> String {
    let body: String = raw
        .replace("\r\n", "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || c == MENTION_PLACEHOLDER))
        .collect();
    body.trim_end().to_owned()
}

fn rank(kind: &RangeKind) -> u8 {
    match kind {
        RangeKind::Bold => 0,
        RangeKind::Italic => 1,
        RangeKind::Strike => 2,
        RangeKind::Spoiler => 3,
        RangeKind::Mono => 4,
        RangeKind::Link(_) => 5,
        RangeKind::Mention(_) => 6,
        RangeKind::MentionAll => 7,
    }
}

/// The order ranges are kept in: by start, the longer first, then by kind.
pub(crate) fn sort_ranges(ranges: &mut Vec<TextRange>) {
    ranges.sort_by_key(|r| (r.start, Reverse(r.len), rank(&r.kind)));
    ranges.dedup();
}

/// Whether `url` may be a link: http or https with something after it, no white space or
/// control character, and an address a receiver draws as a link (`richtext::allowed_href`: no
/// user name, no empty host label, no character that hides in an address), so the composer makes
/// no link range that no receiver shows.
fn is_web(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && crate::richtext::allowed_href(url).is_some()
}

/// The mark [`mask_html`] puts for a `<`: the first of a few inert ASCII punctuation marks that
/// `src` does not hold (so a destination that holds it had a `<` there), else `?`. Worked out once
/// per source ([`Work::new`]): it reads the whole source.
fn lt_mask(src: &str) -> (char, bool) {
    ['?', '^', '%', '$']
        .into_iter()
        .find(|&m| !src.contains(m))
        .map_or(('?', false), |m| (m, true))
}

/// `src` with every `<` that does not start `<http://` or `<https://` replaced by `mask`, another
/// ASCII punctuation mark ([`lt_mask`]; same length, same flanking): the parser sees no raw HTML.
fn mask_html(src: &str, mask: char) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    for (i, c) in src.char_indices() {
        if c == '<' {
            let rest = &b[i + 1..];
            let auto = |p: &str| {
                rest.len() >= p.len() && rest[..p.len()].eq_ignore_ascii_case(p.as_bytes())
            };
            out.push(if auto("http://") || auto("https://") {
                '<'
            } else {
                mask
            });
        } else {
            out.push(c);
        }
    }
    out
}

fn starts_ci(rest: &[u8], p: &[u8]) -> bool {
    rest.len() >= p.len() && rest[..p.len()].eq_ignore_ascii_case(p)
}

/// Where a bare address ends, as cmark-gfm's `autolink_delim` has it: `url` is cut at white space
/// or `<` already (`next` is the byte after it); the trailing `?!.,:*_~'"` are not part of it, nor
/// is a `;` (an entity-like `&name;` tail goes whole), nor a `)` that nothing opened. Two more of
/// our own: a trailing `|`, because `||` is the spoiler marker (`||https://x.y||` is a spoiler over
/// the address), and a trailing backslash that escapes the character after it (`\*https://x.y\*`
/// is the address between two stars; the last of an odd run of backslashes only, `\\` escapes
/// nothing). Linear: the parentheses are counted once.
fn trim_url_end(url: &str, next: Option<u8>) -> usize {
    let b = url.as_bytes();
    let opens = b.iter().filter(|&&c| c == b'(').count();
    let mut closes = b.iter().filter(|&&c| c == b')').count();
    let mut len = b.len();
    while len > 0 {
        match b[len - 1] {
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' | b'|' => {
                len -= 1;
            }
            b'\\'
                if b.get(len)
                    .copied()
                    .or(next)
                    .is_some_and(|c| c.is_ascii_punctuation())
                    && b[..len].iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 1 =>
            {
                len -= 1;
            }
            b';' => {
                let mut k = len - 1;
                while k > 0 && b[k - 1].is_ascii_alphabetic() {
                    k -= 1;
                }
                len = if k > 0 && k < len - 1 && b[k - 1] == b'&' {
                    k - 1
                } else {
                    len - 1
                };
            }
            b')' => {
                if closes <= opens {
                    break;
                }
                closes -= 1;
                len -= 1;
            }
            _ => break,
        }
    }
    len
}

/// Whether `at` lies in one of `ranges` (sorted, not overlapping).
fn in_ranges(ranges: &[Range<usize>], at: usize) -> bool {
    let k = ranges.partition_point(|r| r.end <= at);
    ranges.get(k).is_some_and(|r| r.start <= at)
}

/// Where no bare address of `src` starts and where one ends at the latest, as sorted merged
/// ranges: code spans and blocks, link destinations (`](…)` of an inline link or an image), the
/// text of an inline link the reader makes for `allow` (cmark-gfm links nothing inside a link's
/// text; judged on its real destination, [`link_dest`], as [`Work::close_link`] judges it),
/// images and autolinks. `mask` and `unique` are the source's [`lt_mask`].
fn zones(src: &str, allow: Allow, (mask, unique): (char, bool)) -> Vec<Range<usize>> {
    #[derive(PartialEq)]
    enum Kind {
        /// An inline link, with the destination the parsed copy gave.
        Inline(String),
        Other,
        Image,
        Autolink,
    }
    struct Fr {
        range: Range<usize>,
        child_end: usize,
        kind: Kind,
    }
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut stack: Vec<Fr> = Vec::new();
    let touch = |stack: &mut Vec<Fr>, end: usize| {
        if let Some(f) = stack.last_mut() {
            f.child_end = f.child_end.max(end);
        }
    };
    let masked = mask_html(src, mask);
    for (event, r) in Parser::new_ext(&masked, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        match event {
            Event::Start(Tag::Link {
                link_type,
                ref dest_url,
                ..
            }) => {
                touch(&mut stack, r.end);
                let kind = match link_type {
                    LinkType::Autolink | LinkType::Email => Kind::Autolink,
                    LinkType::Inline => Kind::Inline(dest_url.to_string()),
                    _ => Kind::Other,
                };
                stack.push(Fr {
                    child_end: r.start,
                    range: r,
                    kind,
                });
            }
            Event::Start(Tag::Image { .. }) => {
                touch(&mut stack, r.end);
                stack.push(Fr {
                    child_end: r.start,
                    range: r,
                    kind: Kind::Image,
                });
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(f) = stack.pop() {
                    let tail = src
                        .get(f.child_end..f.range.end)
                        .filter(|t| t.starts_with("]("));
                    // An inline link the reader makes: its text is a zone too.
                    let made = |dest: &str| {
                        allow.link
                            && tail.is_some_and(|t| {
                                link_dest(
                                    t,
                                    masked.get(f.child_end..f.range.end),
                                    dest,
                                    mask,
                                    unique,
                                )
                                .is_some_and(|u| is_web(&u))
                            })
                    };
                    match &f.kind {
                        Kind::Autolink | Kind::Image => out.push(f.range.clone()),
                        Kind::Inline(dest) if made(dest) => out.push(f.range.clone()),
                        _ if tail.is_some() => out.push(f.child_end..f.range.end),
                        _ => {}
                    }
                    touch(&mut stack, r.end);
                }
            }
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => {
                out.push(r.clone());
                touch(&mut stack, r.end);
            }
            _ => touch(&mut stack, r.end),
        }
    }
    out.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        match merged.last_mut() {
            Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// The bare `http(s)://` addresses of `src`: a scheme after any character that is not a letter
/// or digit (as cmark-gfm's `url_match`), but never inside one of `zones` ([`zones`]), and the
/// run ends at the next zone.
fn bare_urls(src: &str, zones: &[Range<usize>]) -> Vec<Range<usize>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let scheme = if starts_ci(&b[i..], b"https://") {
            8
        } else if starts_ci(&b[i..], b"http://") {
            7
        } else {
            0
        };
        if scheme > 0
            && !src[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            && !in_ranges(zones, i)
        {
            let cap = zones
                .get(zones.partition_point(|z| z.start <= i))
                .map_or(src.len(), |z| z.start);
            let run = src[i..cap]
                .find(|c: char| c.is_whitespace() || c == '<')
                .unwrap_or(cap - i);
            let end = i + trim_url_end(&src[i..i + run], b.get(i + run).copied());
            if end > i + scheme {
                out.push(i..end);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// `masked` with the `*`, `_` and `~` of the bare addresses replaced by `?`: no emphasis starts
/// or ends inside an address.
fn mask_urls(masked: String, urls: &[Range<usize>]) -> String {
    let mut bytes = masked.into_bytes();
    for r in urls {
        for b in &mut bytes[r.clone()] {
            if matches!(*b, b'*' | b'_' | b'~') {
                *b = b'?';
            }
        }
    }
    String::from_utf8(bytes).expect("ASCII swaps keep UTF-8")
}

/// The destination of an inline link as the parser reads it from the REAL source: `dest` is the
/// one it read from the parsed copy, whose `<` is masked ([`lt_mask`]), `tail` the link's `](…)`
/// in the source and `masked_tail` the same bytes of the parsed copy. A destination without the
/// mask had no `<` (one in the title is no matter); with a mask the source lacks and no character
/// reference that could make one, the mask is a `<`; else it is read again from the source
/// ([`real_dest`]). [`zones`] and [`Work::close_link`] both judge a link by it.
fn link_dest(
    tail: &str,
    masked_tail: Option<&str>,
    dest: &str,
    mask: char,
    unique: bool,
) -> Option<String> {
    if masked_tail == Some(tail) || !dest.contains(mask) {
        Some(dest.to_owned())
    } else if unique && !tail.contains('&') {
        Some(dest.replace(mask, "<"))
    } else {
        real_dest(tail)
    }
}

/// The destination of the inline link whose tail (`](…)`) is `tail`, as the parser reads it from
/// the REAL source (the parsed copy has its `<` masked), alone, so a container's prefix on a
/// continuation line is a case it cannot read.
fn real_dest(tail: &str) -> Option<String> {
    let probe = format!("[x{tail}");
    for (event, r) in Parser::new(&probe).into_offset_iter() {
        if let Event::Start(Tag::Link {
            link_type: LinkType::Inline,
            dest_url,
            ..
        }) = event
        {
            return (r.start == 0 && r.end == probe.len()).then(|| dest_url.to_string());
        }
    }
    None
}

/// The flags of a body line's bytes: `styled`, under any range; `mono`, a code span's content
/// (a Mono range); `spoiler`, under a spoiler.
#[derive(Clone, Copy)]
struct LineMarks<'a> {
    styled: &'a [bool],
    mono: &'a [bool],
    spoiler: &'a [bool],
}

impl<'a> LineMarks<'a> {
    fn of(&self, r: Range<usize>) -> LineMarks<'a> {
        LineMarks {
            styled: &self.styled[r.clone()],
            mono: &self.mono[r.clone()],
            spoiler: &self.spoiler[r],
        }
    }
}

/// How a receiver reads a line that opens a block.
#[derive(Clone, Copy)]
enum Opener {
    /// ```` ```code``` ````: the block is this line.
    OneLine,
    /// A fence of `len` marks `ch`; a closing line may stand up to `container + 3` columns in.
    Fence {
        ch: u8,
        len: usize,
        container: usize,
    },
}

/// The leading white space of `line` from `from`: where it ends and its columns (a tab is four
/// spaces, as `richtext` sends it).
fn blank_cols(line: &[u8], from: usize) -> (usize, usize) {
    let mut cols = 0;
    let mut to = from;
    while let Some(&x) = line.get(to).filter(|&&x| x == b' ' || x == b'\t') {
        cols += if x == b'\t' { 4 } else { 1 };
        to += 1;
    }
    (to, cols)
}

/// Where a receiver's fence would open on the body line `line` (bytes of the body as it will
/// be, with the flags of `marks`), as `html.rs` `list_marker` and `fence_open` read it: after up
/// to three columns of white space, or after a list item's marker (`-`, `*`, `+`, or one to nine
/// digits and `.` or `)`) and a gap of one to four columns (a tab is four spaces there), a run of
/// three or more backticks or tildes none of whose marks carries a range (a style a person set
/// on the marks makes them text). A backtick run opens no fence when the rest of the line holds
/// a backtick or code, unless the rest ends in a closing run at least as long with no other run
/// of the opener's length before it (the one-line block). A tilde run needs nothing more
/// (CommonMark allows backticks and tildes in a tilde fence's info string). The run's offsets in
/// `line`, and how the receiver reads it.
fn fence_run(line: &[u8], marks: LineMarks) -> Option<(Range<usize>, Opener)> {
    let (at, cols) = blank_cols(line, 0);
    if cols > 3 {
        return None;
    }
    let is_mark = |x: Option<&u8>| matches!(x, Some(b'`' | b'~'));
    let (start, container) = if is_mark(line.get(at)) {
        (at, 0)
    } else {
        let digits = line[at..].iter().take_while(|x| x.is_ascii_digit()).count();
        let width = match line.get(at) {
            Some(b'-' | b'*' | b'+') => 1,
            Some(_)
                if (1..=9).contains(&digits)
                    && matches!(line.get(at + digits), Some(b'.' | b')')) =>
            {
                digits + 1
            }
            _ => return None,
        };
        let (to, gap) = blank_cols(line, at + width);
        if !(1..=4).contains(&gap) || !is_mark(line.get(to)) {
            return None;
        }
        (to, cols + width + gap)
    };
    let c = line[start];
    let n = line[start..].iter().take_while(|&&x| x == c).count();
    let after = start + n;
    if n < 3 || marks.styled[start..after].contains(&true) {
        return None;
    }
    if c == b'`' {
        let rest = &line[after..];
        let one_line = std::str::from_utf8(rest).is_ok_and(|rest| {
            let tail = rest.trim_end();
            let run = tail.bytes().rev().take_while(|&x| x == b'`').count();
            run >= n && run < tail.chars().count() && !has_run_of(&tail[..tail.len() - run], n)
        });
        if one_line {
            return Some((start..after, Opener::OneLine));
        }
        if rest.contains(&b'`') || marks.mono[after..].contains(&true) {
            return None;
        }
    }
    Some((
        start..after,
        Opener::Fence {
            ch: c,
            len: n,
            container,
        },
    ))
}

/// Whether `t` holds a run of exactly `len` backticks.
fn has_run_of(t: &str, len: usize) -> bool {
    t.split(|x: char| x != '`').any(|r| r.len() == len)
}

/// Whether the body line `line` closes a fence of `len` marks `ch` opened with `container`, as
/// `html.rs` `fence_close` reads it: a run of at least `len` of the same mark up to
/// `container + 3` columns in with only spaces (U+0020; one `\r` before the end counts as the
/// end) after it, never a tab (`richtext` writes it as four spaces and records it) or U+00A0, as
/// pulldown-cmark reads a closing fence; or (backticks) a line that does not start with a
/// backtick and ends in such a run after any white space; either way not when the run's first
/// mark carries a range the receiver draws.
fn fence_closes(line: &[u8], styled: &[bool], ch: u8, len: usize, container: usize) -> bool {
    let (sp, cols) = blank_cols(line, 0);
    let n = line[sp..].iter().take_while(|&&x| x == ch).count();
    let rest = &line[sp + n..];
    if cols <= container + 3
        && n >= len
        && rest
            .strip_suffix(b"\r".as_slice())
            .unwrap_or(rest)
            .iter()
            .all(|&x| x == b' ')
        && !styled[sp]
    {
        return true;
    }
    if ch != b'`' {
        return false;
    }
    let Ok(t) = std::str::from_utf8(line) else {
        return false;
    };
    let tr = t.trim_end();
    let run = tr.bytes().rev().take_while(|&x| x == b'`').count();
    let at = tr.len() - run;
    run >= len && at > 0 && !t.trim_start().starts_with('`') && !styled[at]
}

/// The body's lines (split at `\n`, U+2028 and U+2029, as `richtext` and the receiver split
/// them), without their separators.
fn body_lines(bytes: &[u8]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut k) = (0, 0);
    while k <= bytes.len() {
        let sep = match bytes.get(k) {
            None => 0,
            Some(b'\n') => 1,
            Some(0xE2)
                if bytes.get(k + 1) == Some(&0x80)
                    && matches!(bytes.get(k + 2), Some(0xA8 | 0xA9)) =>
            {
                3
            }
            _ => {
                k += 1;
                continue;
            }
        };
        out.push(start..k);
        k += sep.max(1);
        start = k;
    }
    out
}

/// The receiver's block that line `k` opens ([`fence_run`]): the last of its lines (a fence runs
/// to its closing line, [`fence_closes`], or the end of the text; the receiver reads no opener
/// inside it), and whether it stays code (a spoiler on any of its lines makes it text).
fn receiver_block(
    bytes: &[u8],
    lines: &[Range<usize>],
    marks: LineMarks,
    k: usize,
    open: Opener,
) -> (usize, bool) {
    let last = match open {
        Opener::OneLine => k,
        Opener::Fence { ch, len, container } => (k + 1..lines.len())
            .find(|&j| {
                let l = lines[j].clone();
                fence_closes(&bytes[l.clone()], &marks.styled[l], ch, len, container)
            })
            .unwrap_or(lines.len() - 1),
    };
    let spoiled = marks.spoiler[lines[k].start..lines[last].end].contains(&true);
    (last, !spoiled)
}

/// A receiver's block, as [`receiver_pass`] finds it: where its run starts in the line that opens
/// it, its last line, and whether it stays code.
#[derive(Clone, Copy)]
struct Opened {
    run: usize,
    last: usize,
    code: bool,
}

/// The receiver's blocks of the body `bytes` with the flags of `marks`, in one pass over its
/// lines as `html.rs` `text_blocks` reads them: a line opens a block ([`fence_run`]), the block
/// runs to its closing line or the end ([`receiver_block`]), and no line inside it, its closing
/// line included, opens another. For each line, the block it opens, if any.
fn receiver_pass(bytes: &[u8], lines: &[Range<usize>], marks: LineMarks) -> Vec<Option<Opened>> {
    let mut out = vec![None; lines.len()];
    let mut k = 0;
    while k < lines.len() {
        let line = lines[k].clone();
        let Some((run, open)) = fence_run(&bytes[line.clone()], marks.of(line)) else {
            k += 1;
            continue;
        };
        let (last, code) = receiver_block(bytes, lines, marks, k, open);
        out[k] = Some(Opened {
            run: run.start,
            last,
            code,
        });
        k = last + 1;
    }
    out
}

/// Whether a backslash kept before byte `at` of the body line `line` leaves a line that opens
/// no block at all ([`fence_run`]): after three tildes it does not (`~~~\~`: a fence of three).
fn stops_opener(line: &[u8], marks: LineMarks, at: usize) -> bool {
    let with = |v: &[u8], x: u8| [&v[..at], &[x], &v[at..]].concat();
    let flags = |v: &[bool]| [&v[..at], &[false], &v[at..]].concat();
    let (styled, mono, spoiler) = (flags(marks.styled), flags(marks.mono), flags(marks.spoiler));
    let marks = LineMarks {
        styled: &styled,
        mono: &mono,
        spoiler: &spoiler,
    };
    fence_run(&with(line, b'\\'), marks).is_none()
}

/// Whether `line` is blank for a paragraph: white space only, or a chain of quote markers and
/// white space, each `>` at most three columns after the line's start or the previous marker
/// and its one optional space (`>`, `> >`); `    >` and `>     >` are text (a tab moves to the
/// next multiple of four columns).
fn quote_blank(line: &str) -> bool {
    let mut col = 0;
    // Columns of white space before the next marker (a tab after a marker gives its rest).
    let mut lead = 0;
    let mut after_marker = false;
    for c in line.chars() {
        match c {
            ' ' | '\t' => {
                let w = if c == '\t' { 4 - col % 4 } else { 1 };
                col += w;
                // The marker's optional space is one column of what follows it.
                lead += if after_marker { w - 1 } else { w };
                after_marker = false;
            }
            '>' if lead <= 3 => {
                col += 1;
                lead = 0;
                after_marker = true;
            }
            c if c.is_whitespace() => {}
            _ => return false,
        }
    }
    true
}

#[derive(Clone)]
enum Open {
    Emphasis,
    Strong,
    Strike,
    Link(LinkType, String),
}

struct Frame {
    open: Open,
    range: Range<usize>,
    /// The end of the newest thing inside it (where a link's text ends).
    child_end: usize,
}

struct Work<'a> {
    src: &'a str,
    /// What is cut out of the source (markers, escaping backslashes).
    cuts: Vec<Range<usize>>,
    /// Source that no pass looks into (code, link targets, images, bare addresses); sorted and
    /// merged by [`Work::seal`].
    protect: Vec<Range<usize>>,
    /// Code blocks: no spoiler may reach into one.
    blocks: Vec<Range<usize>>,
    /// The fenced ones of them.
    fences: Vec<Range<usize>>,
    /// Spans in source offsets of their content.
    spans: Vec<(Range<usize>, RangeKind)>,
    /// Source offsets of characters a backslash escaped, ascending.
    escaped: Vec<usize>,
    /// What gives the text its structure and no span: a list item's marker, a thematic break
    /// (the writer leaves them unescaped).
    structure: Vec<Range<usize>>,
    /// The backtick runs of code spans and the `<` and `>` of autolinks (the writer's third
    /// writing escapes them).
    delims: Vec<Range<usize>>,
    /// `back[i]`: how many of `*`, `_`, `~` stand directly before byte `i`; `fwd[i]`: from it.
    back: Vec<u32>,
    fwd: Vec<u32>,
    /// The source's [`lt_mask`]: the mark of a `<` in the parsed copy, and whether `src` holds
    /// none of it.
    mask: char,
    unique: bool,
}

/// The runs of marker characters (`*`, `_`, `~`) around every offset, once.
fn mark_runs(src: &str) -> (Vec<u32>, Vec<u32>) {
    let b = src.as_bytes();
    let n = b.len();
    let is = |c: u8| matches!(c, b'*' | b'_' | b'~');
    let mut back = vec![0u32; n + 1];
    for i in 1..=n {
        back[i] = if is(b[i - 1]) { back[i - 1] + 1 } else { 0 };
    }
    let mut fwd = vec![0u32; n + 1];
    for i in (0..n).rev() {
        fwd[i] = if is(b[i]) { fwd[i + 1] + 1 } else { 0 };
    }
    (back, fwd)
}

/// Whether a span may stand between `before` and `after`: no letter or digit right there.
fn word_edge(before: Option<char>, after: Option<char>) -> bool {
    !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
}

impl<'a> Work<'a> {
    fn new(src: &'a str) -> Self {
        let (back, fwd) = mark_runs(src);
        let (mask, unique) = lt_mask(src);
        Self {
            src,
            cuts: Vec::new(),
            protect: Vec::new(),
            blocks: Vec::new(),
            fences: Vec::new(),
            spans: Vec::new(),
            escaped: Vec::new(),
            structure: Vec::new(),
            delims: Vec::new(),
            back,
            fwd,
            mask,
            unique,
        }
    }

    /// Sorts and merges `protect`, so a look is a binary search.
    fn seal(&mut self) {
        self.protect.sort_by_key(|r| (r.start, r.end));
        let mut merged: Vec<Range<usize>> = Vec::new();
        for r in self.protect.drain(..) {
            match merged.last_mut() {
                Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
                _ => merged.push(r),
            }
        }
        self.protect = merged;
    }

    fn is_protected(&self, at: usize) -> bool {
        let k = self.protect.partition_point(|r| r.end <= at);
        self.protect.get(k).is_some_and(|r| r.start <= at)
    }

    fn is_escaped(&self, at: usize) -> bool {
        self.escaped.binary_search(&at).is_ok()
    }

    /// Whether a span of `r` may stand here: no letter or digit right before or after it, looking
    /// past the marker characters around it (`a***b***`: the inner span has `a` before it).
    fn at_word_edge(&self, r: &Range<usize>) -> bool {
        let from = r.start - self.back[r.start] as usize;
        let to = r.end + self.fwd[r.end] as usize;
        word_edge(
            self.src[..from].chars().next_back(),
            self.src[to..].chars().next(),
        )
    }

    fn walk(&mut self, allow: Allow, urls: &[Range<usize>]) {
        let masked = mask_urls(mask_html(self.src, self.mask), urls);
        let mut frames: Vec<Frame> = Vec::new();
        let (mut image, mut block) = (0usize, 0usize);
        let touch = |frames: &mut Vec<Frame>, end: usize| {
            if let Some(f) = frames.last_mut() {
                f.child_end = f.child_end.max(end);
            }
        };
        for (event, r) in Parser::new_ext(&masked, Options::ENABLE_STRIKETHROUGH).into_offset_iter()
        {
            match event {
                Event::Start(tag) => {
                    if image > 0 {
                        if matches!(tag, Tag::Image { .. }) {
                            image += 1;
                        }
                        continue;
                    }
                    if block > 0 {
                        continue;
                    }
                    touch(&mut frames, r.end);
                    let open = match tag {
                        Tag::Image { .. } => {
                            self.protect.push(r.clone());
                            image = 1;
                            continue;
                        }
                        Tag::CodeBlock(kind) => {
                            // Fenced or indented: as typed.
                            self.protect.push(r.clone());
                            self.blocks.push(r.clone());
                            if matches!(kind, pulldown_cmark::CodeBlockKind::Fenced(_)) {
                                self.fences.push(r.clone());
                            }
                            block = 1;
                            continue;
                        }
                        Tag::Item => {
                            // The marker: `-`, `*`, `+`, or digits and `.` or `)`.
                            let b = self.src.as_bytes();
                            let digits = b[r.start..]
                                .iter()
                                .take_while(|c| c.is_ascii_digit())
                                .count();
                            let width = if digits > 0 { digits + 1 } else { 1 };
                            self.structure.push(r.start..(r.start + width).min(r.end));
                            continue;
                        }
                        Tag::Emphasis => Open::Emphasis,
                        Tag::Strong => Open::Strong,
                        Tag::Strikethrough => Open::Strike,
                        Tag::Link {
                            link_type,
                            dest_url,
                            ..
                        } => Open::Link(link_type, dest_url.to_string()),
                        _ => continue,
                    };
                    frames.push(Frame {
                        open,
                        child_end: r.start,
                        range: r,
                    });
                }
                Event::End(end) => match end {
                    TagEnd::Image => image = image.saturating_sub(1),
                    TagEnd::CodeBlock => block = 0,
                    TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link
                        if image == 0 && block == 0 =>
                    {
                        if let Some(f) = frames.pop() {
                            self.close(&f, allow, &masked);
                            touch(&mut frames, r.end);
                        }
                    }
                    _ => {}
                },
                Event::Rule if image == 0 && block == 0 => self.structure.push(r),
                Event::Code(_) if image == 0 && block == 0 => {
                    touch(&mut frames, r.end);
                    self.code(r, allow);
                }
                _ if image == 0 && block == 0 => touch(&mut frames, r.end),
                _ => {}
            }
        }
    }

    /// A code span at `r` (backticks included).
    fn code(&mut self, r: Range<usize>, allow: Allow) {
        self.protect.push(r.clone());
        let t = &self.src[r.clone()];
        let n = t.bytes().take_while(|b| *b == b'`').count();
        if n == 0 || t.len() < 2 * n || !t.ends_with(&"`".repeat(n)) {
            return;
        }
        self.delims.push(r.start..r.start + n);
        self.delims.push(r.end - n..r.end);
        if !allow.mono {
            return;
        }
        self.cuts.push(r.start..r.start + n);
        self.cuts.push(r.end - n..r.end);
        let (mut a, mut b) = (r.start + n, r.end - n);
        // CommonMark strips one space on each side of content that has both and is not blank.
        let inner = &self.src[a..b];
        if inner.len() >= 2
            && inner.starts_with(' ')
            && inner.ends_with(' ')
            && !inner.trim_matches(' ').is_empty()
        {
            self.cuts.push(a..a + 1);
            self.cuts.push(b - 1..b);
            a += 1;
            b -= 1;
        }
        if a < b {
            self.spans.push((a..b, RangeKind::Mono));
        }
    }

    /// An inline element that ended (`masked` is the copy the parser read).
    fn close(&mut self, f: &Frame, allow: Allow, masked: &str) {
        let r = f.range.clone();
        let b = self.src.as_bytes();
        let (len, kind) = match &f.open {
            Open::Emphasis if allow.italic => (1, RangeKind::Italic),
            Open::Strong if allow.bold => (2, RangeKind::Bold),
            Open::Strike if allow.strike => (2, RangeKind::Strike),
            Open::Link(link_type, dest) => {
                return self.close_link(f, link_type, dest, allow, masked);
            }
            _ => return,
        };
        if r.len() < 2 * len + 1 {
            return;
        }
        let (head, tail) = (&b[r.start..r.start + len], &b[r.end - len..r.end]);
        let marker = |m: &[u8]| match kind {
            RangeKind::Strike => m == b"~~",
            RangeKind::Bold => m == b"**" || m == b"__",
            _ => m == b"*" || m == b"_",
        };
        if head != tail || !marker(head) || !self.at_word_edge(&r) {
            return;
        }
        self.cuts.push(r.start..r.start + len);
        self.cuts.push(r.end - len..r.end);
        self.spans.push((r.start + len..r.end - len, kind));
    }

    fn close_link(
        &mut self,
        f: &Frame,
        link_type: &LinkType,
        dest: &str,
        allow: Allow,
        masked: &str,
    ) {
        let r = f.range.clone();
        let b = self.src.as_bytes();
        match link_type {
            LinkType::Autolink | LinkType::Email => {
                if b.get(r.start) != Some(&b'<') || r.len() < 3 || b[r.end - 1] != b'>' {
                    return;
                }
                // Whatever becomes of it, what is inside stays as typed.
                self.protect.push(r.clone());
                self.delims.push(r.start..r.start + 1);
                self.delims.push(r.end - 1..r.end);
                let url = &self.src[r.start + 1..r.end - 1];
                if *link_type != LinkType::Autolink || !allow.link || !is_web(url) {
                    return;
                }
                self.cuts.push(r.start..r.start + 1);
                self.cuts.push(r.end - 1..r.end);
                self.spans
                    .push((r.start + 1..r.end - 1, RangeKind::Link(url.to_owned())));
            }
            LinkType::Inline => {
                let end = f.child_end;
                if b.get(r.start) != Some(&b'[')
                    || end <= r.start + 1
                    || end > r.end
                    || !self.src[end..r.end].starts_with("](")
                {
                    return;
                }
                self.protect.push(end..r.end);
                if !allow.link {
                    return;
                }
                // The parsed copy has its `<` changed ([`lt_mask`]; no bare address reaches into
                // a destination): the real destination, as [`zones`] reads it.
                let tail = &self.src[end..r.end];
                let url = link_dest(tail, masked.get(end..r.end), dest, self.mask, self.unique);
                let Some(url) = url.filter(|u| is_web(u)) else {
                    return;
                };
                self.cuts.push(r.start..r.start + 1);
                self.cuts.push(end..r.end);
                self.spans.push((r.start + 1..end, RangeKind::Link(url)));
            }
            _ => {}
        }
    }

    /// Backslash escapes outside code lose their backslash ([`Work::fence_escapes`] puts back
    /// the few that keep a line from being a receiver's fence).
    fn escapes(&mut self) {
        let b = self.src.as_bytes();
        let mut i = 0;
        while i + 1 < b.len() {
            if b[i] == b'\\' && b[i + 1].is_ascii_punctuation() && !self.is_protected(i) {
                self.cuts.push(i..i + 1);
                self.escaped.push(i + 1);
                i += 2;
            } else {
                i += 1;
            }
        }
    }

    /// The escapes whose backslash stays, decided on the BODY as it will be (every cut made,
    /// the white space at its end gone, so a range there counts for nothing): where a body line
    /// (split at `\n`, U+2028 and U+2029, as `richtext` and the receiver split it) would open a
    /// receiver's block ([`fence_run`]) that the receiver keeps as code ([`receiver_block`]: no
    /// spoiler on its lines) with a run that holds an escaped mark but not only escaped ones
    /// (`\```py`, ``` ``\`py ```), the backslash of its first escaped mark stays when the line then
    /// opens no block ([`stops_opener`]); so does an escaped list item's marker before such a run
    /// (`\- ~~~`), not before a run escaped mark by mark. A range styles the run's marks only
    /// when a receiver draws it (a link: an address `richtext` takes that no spoiler takes away).
    /// The lines are
    /// read as the receiver reads them: no opener inside a block it opened. A run whose every
    /// mark is escaped (`\`\`\``, the writer's strict form), a run that code-span or strike
    /// markers cut below three (`` \```a`` ``), a run with a mark under a range (`**\```**`), a
    /// backtick run the receiver reads as no fence (`` \`\``` `x` `` ``: a backtick in the rest)
    /// and a block a spoiler turns into text (`\```a ||b|| ````) keep none: it exists only so that
    /// no receiver reads a code block the person did not type.
    fn fence_escapes(&mut self) {
        let b = self.src.as_bytes();
        // A mark of a run, or a list item's marker before one.
        if !self
            .escaped
            .iter()
            .any(|&e| matches!(b[e], b'`' | b'~' | b'-' | b'*' | b'+' | b'.' | b')'))
        {
            return;
        }
        let cuts = merge_ranges(self.cuts.clone());
        // The body's bytes, as offsets of the source.
        let mut view: Vec<usize> = Vec::with_capacity(b.len());
        let mut at = 0;
        for c in &cuts {
            view.extend(at..c.start);
            at = c.end;
        }
        view.extend(at..b.len());
        let bytes: Vec<u8> = view.iter().map(|&i| b[i]).collect();
        // `finish` cuts the white space at the end, and a range there with it.
        let kept = std::str::from_utf8(&bytes).map_or(bytes.len(), |t| t.trim_end().len());
        let flags = |want: &dyn Fn(&RangeKind) -> bool| -> Vec<bool> {
            let rs = merge_ranges(
                self.spans
                    .iter()
                    .filter(|(_, k)| want(k))
                    .map(|(r, _)| r.clone())
                    .collect(),
            );
            view.iter()
                .enumerate()
                .map(|(i, &p)| i < kept && in_ranges(&rs, p))
                .collect()
        };
        // A receiver draws a link range only when `richtext` takes its address and no spoiler
        // takes that address away anywhere in the text (`richtext::spoiled_hrefs`): a link it
        // does not draw leaves its marks as plain text there.
        let spoiled = self.spoiled_hrefs(&view, &bytes[..kept]);
        let drawn = |k: &RangeKind| match k {
            RangeKind::Link(u) => crate::richtext::allowed_href(u.trim())
                .is_some_and(|h| !spoiled.iter().any(|s| s == h)),
            _ => true,
        };
        let (styled, mono, spoiler) = (
            flags(&drawn),
            flags(&|k| *k == RangeKind::Mono),
            flags(&|k| *k == RangeKind::Spoiler),
        );
        let marks = LineMarks {
            styled: &styled,
            mono: &mono,
            spoiler: &spoiler,
        };
        let lines = body_lines(&bytes);
        let mut keep: Vec<usize> = Vec::new();
        let mut k = 0;
        while k < lines.len() {
            let line = lines[k].clone();
            let Some((run, open)) = fence_run(&bytes[line.clone()], marks.of(line.clone())) else {
                k += 1;
                continue;
            };
            let (last, code) = receiver_block(&bytes, &lines, marks, k, open);
            let marks_at = &view[line.start + run.start..line.start + run.end];
            let escaped = marks_at.iter().filter(|&&p| self.is_escaped(p)).count();
            let lb = &bytes[line.clone()];
            // An escaped list item's marker before the run (`\- ~~~`): its `-`, `*`, `+`, or
            // the `.` or `)` after its digits; as for the run's own mark, not before a run whose
            // every mark is escaped (`\- \~\~\~`, the writer's form that escapes everything).
            let (lead, _) = blank_cols(lb, 0);
            let marker = (lead < run.start && escaped < marks_at.len())
                .then(|| lead + lb[lead..].iter().take_while(|x| x.is_ascii_digit()).count())
                .filter(|&o| self.is_escaped(view[line.start + o]));
            let mark = (escaped > 0 && escaped < marks_at.len())
                .then(|| marks_at.iter().position(|&p| self.is_escaped(p)))
                .flatten()
                .map(|i| run.start + i);
            if code
                && let Some(o) = [marker, mark]
                    .into_iter()
                    .flatten()
                    .find(|&o| stops_opener(lb, marks.of(line.clone()), o))
            {
                let first = view[line.start + o];
                // The backslash stands before the run: this line opens nothing.
                keep.push(first - 1);
                k += 1;
                continue;
            }
            k = last + 1;
        }
        if !keep.is_empty() {
            self.cuts
                .retain(|c| !(c.len() == 1 && keep.binary_search(&c.start).is_ok()));
        }
    }

    /// The addresses a receiver's spoil rule takes from every link of the text
    /// (`richtext::spoiled_hrefs`: any part of a link range or of a link the text holds by itself
    /// under a spoiler), read on `body` (the body's bytes, `view` their source offsets) with the
    /// spans found so far. Empty without a spoiler and a link range. The backslashes that
    /// [`Work::fence_escapes`] keeps are not in `body` yet: a backslash beside a fence's mark
    /// moves no address.
    fn spoiled_hrefs(&self, view: &[usize], body: &[u8]) -> Vec<String> {
        let has = |f: fn(&RangeKind) -> bool| self.spans.iter().any(|(_, k)| f(k));
        if !has(|k| *k == RangeKind::Spoiler) || !has(|k| matches!(k, RangeKind::Link(_))) {
            return Vec::new();
        }
        let Ok(body) = std::str::from_utf8(body) else {
            return Vec::new();
        };
        let at = |p: usize| view.partition_point(|&v| v < p).min(body.len());
        let ranges = self
            .spans
            .iter()
            .filter_map(|(r, kind)| {
                let (s, e) = (at(r.start), at(r.end));
                Some(TextRange {
                    start: u32::try_from(s).ok()?,
                    len: u32::try_from(e.checked_sub(s).filter(|&l| l > 0)?).ok()?,
                    kind: kind.clone(),
                })
            })
            .collect();
        let text = Text {
            body: body.to_owned(),
            ranges,
        };
        crate::richtext::spoiled_hrefs(&text, crate::richtext::find_urls(&text.body))
    }

    fn spoilers(&mut self) {
        let s = self.src;
        let b = s.as_bytes();
        // The blank lines, as (start, end of the line without its newline), once; a line of
        // nothing but quote markers is a blank line of a quote ([`quote_blank`]).
        let mut blanks: Vec<(usize, usize)> = Vec::new();
        let mut line_start = 0;
        for line in s.split('\n') {
            let end = line_start + line.len();
            if quote_blank(line) {
                blanks.push((line_start, end));
            }
            line_start = end + 1;
        }
        // The runs of exactly two pipes; an escaped pipe is no part of a run.
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'|' && !self.is_escaped(i) {
                let mut j = i;
                while j < b.len() && b[j] == b'|' && !self.is_escaped(j) {
                    j += 1;
                }
                if j - i == 2 && !self.is_protected(i) && !self.is_protected(i + 1) {
                    tokens.push(i);
                }
                i = j;
            } else {
                i += 1;
            }
        }
        let opens = |t: usize| {
            s[t + 2..]
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace())
                && !s[..t]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
        };
        let closes = |t: usize| {
            s[..t]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace())
                && !s[t + 2..].chars().next().is_some_and(char::is_alphanumeric)
        };
        // A blank line strictly between the two: the first complete line after `a`'s own.
        let blank_between = |a: usize, z: usize| {
            let k = blanks.partition_point(|&(ls, _)| ls <= a);
            blanks.get(k).is_some_and(|&(_, le)| le < z)
        };
        let hits_block = |a: usize, z: usize| {
            let k = self.blocks.partition_point(|r| r.start < z);
            k > 0 && self.blocks[k - 1].end > a
        };
        let mut open: Option<usize> = None;
        let mut found = Vec::new();
        for &t in &tokens {
            match open {
                None => {
                    if opens(t) {
                        open = Some(t);
                    }
                }
                Some(o) => {
                    let broken = blank_between(o + 2, t) || hits_block(o, t);
                    if broken {
                        open = opens(t).then_some(t);
                    } else if closes(t) {
                        found.push((o, t));
                        open = None;
                    }
                }
            }
        }
        for (o, t) in found {
            self.cuts.push(o..o + 2);
            self.cuts.push(t..t + 2);
            self.spans.push((o + 2..t, RangeKind::Spoiler));
        }
    }

    fn finish(self) -> Option<Text> {
        let mut cuts = self.cuts;
        cuts.sort_by_key(|c| (c.start, c.end));
        let mut merged: Vec<Range<usize>> = Vec::new();
        for c in cuts {
            match merged.last_mut() {
                Some(m) if c.start <= m.end => m.end = m.end.max(c.end),
                _ => merged.push(c),
            }
        }
        // Bytes cut before the end of cut k: prefix[k].
        let mut prefix = Vec::with_capacity(merged.len() + 1);
        prefix.push(0usize);
        for c in &merged {
            prefix.push(prefix[prefix.len() - 1] + c.len());
        }
        let map = |off: usize| {
            let k = merged.partition_point(|c| c.end <= off);
            let mut gone = prefix[k];
            if let Some(c) = merged.get(k)
                && c.start < off
            {
                gone += off - c.start;
            }
            off - gone
        };
        let mut body = String::with_capacity(self.src.len());
        let mut at = 0;
        for c in &merged {
            body.push_str(&self.src[at..c.start]);
            at = c.end;
        }
        body.push_str(&self.src[at..]);
        let kept = body.trim_end().len();
        body.truncate(kept);
        if body.trim().is_empty() {
            return None;
        }
        let mut ranges = Vec::new();
        for (r, kind) in self.spans {
            let (start, end) = (map(r.start), map(r.end).min(kept));
            if start < end {
                ranges.push(TextRange {
                    start: u32::try_from(start).ok()?,
                    len: u32::try_from(end - start).ok()?,
                    kind,
                });
            }
        }
        sort_ranges(&mut ranges);
        Some(Text { body, ranges })
    }
}

/// The text `raw` (Markdown as typed in the composer) says, for a chat that carries what
/// `allow` names. `None`: nothing to send.
pub fn parse(raw: &str, allow: Allow) -> Option<Text> {
    let src = clean(raw);
    if src.trim_start().is_empty() {
        return None;
    }
    let mut w = Work::new(&src);
    let urls = bare_urls(&src, &zones(&src, allow, (w.mask, w.unique)));
    w.protect.extend(urls.iter().cloned());
    w.walk(allow, &urls);
    w.seal();
    w.escapes();
    if allow.spoiler {
        w.spoilers();
    }
    w.fence_escapes();
    w.finish()
}

/// The fenced code blocks of `raw` as CommonMark reads it (the text [`parse`] reads, raw HTML
/// hidden as there), not inside a block quote (no receiver reads a quote), in the form a
/// receiver draws a block (`html.rs` `text_blocks`): `(lang, code)`. An info string of one word
/// names the language (cut at a comma), any other is the code's first line (less the one space
/// after the run); the code has no line end at its end. For tests that hold the receiver to
/// what was typed.
#[doc(hidden)]
pub fn typed_code_blocks(raw: &str) -> Vec<(String, String)> {
    let src = clean(raw);
    let masked = mask_html(&src, lt_mask(&src).0);
    let mut out = Vec::new();
    let mut quotes = 0usize;
    let mut open: Option<(String, String)> = None;
    for (event, r) in Parser::new_ext(&masked, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Fenced(_)))
                if quotes == 0 =>
            {
                // The range starts at the fence's run; the info string is the rest of its line.
                let line = src[r.start..].split('\n').next().unwrap_or("");
                let c = line.chars().next().unwrap_or('`');
                let rest = line.trim_start_matches(c);
                let info = rest.trim();
                let word = info.split(',').next().unwrap_or("");
                let lang = word
                    .chars()
                    .all(|c| c.is_alphanumeric() || "+-_#.".contains(c));
                open = Some(if info.is_empty() {
                    (String::new(), String::new())
                } else if lang && !info.contains(char::is_whitespace) {
                    (word.to_owned(), String::new())
                } else {
                    let first = rest.trim_end();
                    let first = first.strip_prefix(' ').unwrap_or(first);
                    (String::new(), format!("{first}\n"))
                });
            }
            Event::Text(t) => {
                if let Some((_, code)) = &mut open {
                    code.push_str(&t);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((lang, mut code)) = open.take() {
                    if code.ends_with('\n') {
                        code.pop();
                    }
                    out.push((lang, code));
                }
            }
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Text to Markdown.

/// A replacement of the bytes `start..end` of a body.
struct Edit {
    start: usize,
    end: usize,
    with: String,
}

/// Where offsets of the old body are after `edits` (sorted, not overlapping): the ends of the
/// edits and the change in length up to each, so a look is a binary search.
struct Shift {
    ends: Vec<usize>,
    delta: Vec<isize>,
}

impl Shift {
    fn new(edits: &[Edit]) -> Self {
        let mut delta = Vec::with_capacity(edits.len() + 1);
        delta.push(0isize);
        for e in edits {
            let last = delta[delta.len() - 1];
            delta.push(last + e.with.len() as isize - (e.end - e.start) as isize);
        }
        Self {
            ends: edits.iter().map(|e| e.end).collect(),
            delta,
        }
    }

    fn moved(&self, off: usize) -> usize {
        let k = self.ends.partition_point(|&e| e <= off);
        (off as isize + self.delta[k]) as usize
    }
}

/// `text` with `edits` applied; its ranges follow.
fn replace(text: &Text, edits: &[Edit]) -> Text {
    let mut body = String::with_capacity(text.body.len());
    let mut at = 0;
    for e in edits {
        body.push_str(&text.body[at..e.start]);
        body.push_str(&e.with);
        at = e.end;
    }
    body.push_str(&text.body[at..]);
    let shift = Shift::new(edits);
    let ranges = text
        .ranges
        .iter()
        .filter(|r| validate_range(&text.body, r).is_ok())
        .filter_map(|r| {
            let (s, e) = (r.start as usize, r.end()? as usize);
            let (s, e) = (shift.moved(s), shift.moved(e));
            (s < e).then(|| TextRange {
                start: s as u32,
                len: (e - s) as u32,
                kind: r.kind.clone(),
            })
        })
        .collect();
    Text { body, ranges }
}

/// How a mentioned person is written out in a text the composer edits: `@Name`.
fn mention_label(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || c == MENTION_PLACEHOLDER {
                ' '
            } else {
                c
            }
        })
        .collect();
    format!("@{name}")
}

/// A mention as the composer shows it: where its `@Name` stands in the shown form, the label
/// and what it mentions.
pub(crate) struct Shown {
    at: usize,
    label: String,
    kind: RangeKind,
}

/// `text` with each mention written out as `@Name` (the mention ranges are gone), and where
/// each label stands in it, in order.
fn shown_form(text: &Text, names: &dyn Names) -> (Text, Vec<Shown>) {
    let mut edits = Vec::new();
    let mut kinds = Vec::new();
    // Sorted by start, each one valid.
    for r in text.shown_mentions() {
        let name = match &r.kind {
            RangeKind::Mention(user) => names.display_name(user),
            _ => "everyone".to_owned(),
        };
        edits.push(Edit {
            start: r.start as usize,
            end: r.start as usize + MENTION_PLACEHOLDER.len_utf8(),
            with: mention_label(&name),
        });
        kinds.push(r.kind.clone());
    }
    let mut out = replace(text, &edits);
    out.ranges
        .retain(|r| !matches!(r.kind, RangeKind::Mention(_) | RangeKind::MentionAll));
    let shift = Shift::new(&edits);
    let labels = edits
        .into_iter()
        .zip(kinds)
        .map(|(e, kind)| Shown {
            at: shift.moved(e.start),
            label: e.with,
            kind,
        })
        .collect();
    (out, labels)
}

/// What the composer is prefilled with before it becomes Markdown: [`shown_form`] without what
/// the composer never sends ([`sendable`]), the labels moved with it. [`to_markdown`] writes it,
/// [`with_mentions_of`] lines the typed text up with it.
pub(crate) fn prefill_form(text: &Text, names: &dyn Names) -> (Text, Vec<Shown>) {
    let (shown, mut labels) = shown_form(text, names);
    let edits = unsendable(&shown.body);
    if edits.is_empty() {
        return (shown, labels);
    }
    // A label holds nothing that is dropped ([`mention_label`]): its start moves with the rest.
    let shift = Shift::new(&edits);
    for l in &mut labels {
        l.at = shift.moved(l.at);
    }
    (replace(&shown, &edits), labels)
}

/// Whether `a` and `b` say the same: the same body (trailing white space aside) and the same
/// ranges in whatever order.
pub fn same_text(a: &Text, b: &Text) -> bool {
    let sorted = |t: &Text| {
        let mut r = t.ranges.clone();
        sort_ranges(&mut r);
        r
    };
    a.body.trim_end() == b.body.trim_end() && sorted(a) == sorted(b)
}

/// `typed` (what the composer held after an edit) with the mentions of `original` put back
/// where their `@Name` still stands, in order: a person the user did not touch stays mentioned.
/// A name stands where no NEW letter or digit touches it (`@Arina` is no `@Ari`; a letter that
/// stood next to it in the shown form, as in `@Ariさん` or the next mention's label, is no
/// change) and no edge of a typed range falls inside it. The typed body is lined up with the
/// shown form by their common start and end: a name wholly in either keeps its own mention
/// there, and only the names in between are looked for, in order, between those. A name that
/// was changed or removed is plain text now.
pub fn with_mentions_of(typed: Text, original: &Text, names: &dyn Names) -> Text {
    let (shown, labels) = prefill_form(original, names);
    if labels.is_empty() {
        return typed;
    }
    let (s, t) = (shown.body.as_str(), typed.body.as_str());
    // Every edge of a typed range, sorted: "an edge strictly inside" is one binary search.
    let mut edges: Vec<usize> = typed
        .ranges
        .iter()
        .flat_map(|r| [r.start as usize, r.start as usize + r.len as usize])
        .collect();
    edges.sort_unstable();
    let inside = |from: usize, to: usize| {
        let k = edges.partition_point(|&e| e <= from);
        edges.get(k).is_some_and(|&e| e < to)
    };
    let letter = |c: Option<char>| c.filter(|c| c.is_alphanumeric());
    // What stood beside label `l` in the shown form.
    let was = |l: &Shown| {
        (
            letter(s[..l.at].chars().next_back()),
            letter(s[l.at + l.label.len()..].chars().next()),
        )
    };
    // What stands beside `at..end` in the typed body.
    let now = |at: usize, end: usize| {
        (
            letter(t[..at].chars().next_back()),
            letter(t[end..].chars().next()),
        )
    };
    // A letter or digit beside the label is fine when the same one stood beside it.
    let calm = |now: Option<char>, was: Option<char>| now.is_none() || now == was;
    let stands = |at: usize, l: &Shown| {
        let end = at + l.label.len();
        let ((nb, na), (wb, wa)) = (now(at, end), was(l));
        calm(nb, wb) && calm(na, wa) && !inside(at, end)
    };
    // The common start and end of the two bodies, at character edges in both.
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
    // A label at `at` in the common end stands at `at + t.len() - s.len()` in the typed body.
    let head = labels.partition_point(|l| l.at + l.label.len() <= pre);
    let tail = labels.partition_point(|l| l.at < s.len() - suf);
    let moved = |l: &Shown| l.at + t.len() - s.len();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (k, l) in labels[..head].iter().enumerate() {
        if stands(l.at, l) {
            found.push((l.at, k));
        }
    }
    // The names in between, in order, between the last name of the start and the first of
    // the end. Each distinct label is looked for once; its places are kept by the letters
    // beside them, so each name finds its first fitting place after the last one found.
    let lo = labels[..head].last().map_or(0, |l| l.at + l.label.len());
    let hi = labels.get(tail).map_or(t.len(), moved);
    type Spots = HashMap<(Option<char>, Option<char>), Vec<usize>>;
    let mut places: HashMap<&str, Spots> = HashMap::new();
    let mut cursor = lo;
    for (k, l) in labels.iter().enumerate().take(tail).skip(head) {
        let spots = places.entry(l.label.as_str()).or_insert_with(|| {
            let mut spots = Spots::new();
            for (p, _) in t[lo..hi].match_indices(l.label.as_str()) {
                let (at, end) = (lo + p, lo + p + l.label.len());
                if !inside(at, end) {
                    spots.entry(now(at, end)).or_default().push(at);
                }
            }
            spots
        });
        let (wb, wa) = was(l);
        let mut keys = [(None, None), (wb, None), (None, wa), (wb, wa)];
        keys.sort_unstable();
        let mut best: Option<usize> = None;
        for (i, key) in keys.iter().enumerate() {
            if i > 0 && keys[i - 1] == *key {
                continue;
            }
            let Some(at) = spots
                .get(key)
                .and_then(|v| v.get(v.partition_point(|&p| p < cursor)))
            else {
                continue;
            };
            best = Some(best.map_or(*at, |b| b.min(*at)));
        }
        if let Some(at) = best {
            found.push((at, k));
            cursor = at + l.label.len();
        }
    }
    for (k, l) in labels.iter().enumerate().skip(tail) {
        if stands(moved(l), l) {
            found.push((moved(l), k));
        }
    }
    let edits: Vec<Edit> = found
        .iter()
        .map(|&(at, k)| Edit {
            start: at,
            end: at + labels[k].label.len(),
            with: MENTION_PLACEHOLDER.to_string(),
        })
        .collect();
    let mut out = replace(&typed, &edits);
    let shift = Shift::new(&edits);
    for (e, &(_, k)) in edits.iter().zip(&found) {
        out.ranges.push(TextRange {
            start: shift.moved(e.start) as u32,
            len: MENTION_PLACEHOLDER.len_utf8() as u32,
            kind: labels[k].kind.clone(),
        });
    }
    out.ranges.retain(|r| validate_range(&out.body, r).is_ok());
    sort_ranges(&mut out.ranges);
    out
}

/// A range in the form the writer says it: inside one line, no white space at its edges.
#[derive(Clone)]
struct Piece {
    start: usize,
    end: usize,
    kind: RangeKind,
}

/// Whether the writer says `kind` for a chat that carries what `allow` names.
fn allowed(kind: &RangeKind, allow: Allow) -> bool {
    match kind {
        RangeKind::Bold => allow.bold,
        RangeKind::Italic => allow.italic,
        RangeKind::Strike => allow.strike,
        RangeKind::Spoiler => allow.spoiler,
        RangeKind::Mono => allow.mono,
        RangeKind::Link(_) => allow.link,
        _ => false,
    }
}

/// What the reader of a chat that carries `allow` takes from `body` as no text of its own: its
/// protected source (code spans and blocks even with monospace off, link destinations, images,
/// autolinks made or refused, bare addresses) and the structure of its lines (a list item's marker,
/// a thematic break). The writer sets these down as they are, with no escape.
struct Quiet {
    /// Protected source, merged.
    protect: Vec<Range<usize>>,
    /// The structure, by start.
    structure: Vec<Range<usize>>,
    /// The code blocks.
    blocks: Vec<Range<usize>>,
    /// The fenced ones of them (a receiver draws no indented block).
    fences: Vec<Range<usize>>,
    /// The bare addresses.
    urls: Vec<Range<usize>>,
    /// The backtick runs of code spans and the `<` and `>` of autolinks, merged.
    delims: Vec<Range<usize>>,
}

fn merge_ranges(mut v: Vec<Range<usize>>) -> Vec<Range<usize>> {
    v.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in v {
        match out.last_mut() {
            Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// `a` without `b` (both sorted and merged).
fn subtract(a: &[Range<usize>], b: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut k = 0;
    for r in a {
        while k < b.len() && b[k].end <= r.start {
            k += 1;
        }
        let mut from = r.start;
        let mut j = k;
        while j < b.len() && b[j].start < r.end {
            if b[j].start > from {
                out.push(from..b[j].start);
            }
            from = from.max(b[j].end);
            j += 1;
        }
        if from < r.end {
            out.push(from..r.end);
        }
    }
    out
}

/// Bytes [`quiet_of`] reads at most in its walks again after blocks a receiver does not draw.
const QUIET_BUDGET: usize = 4 * 1024 * 1024;

/// [`Quiet`] of `text`'s body for `allow`, read with its ranges: a code block of the walk that a
/// receiver does not draw with those ranges is no block. That is a fence whose opening line does
/// not open a block in the receiver's one pass over the body ([`receiver_pass`]: a line inside a
/// block it opened or the line that closes one opens none; [`fence_run`]: a fence's mark under a
/// range it draws, code in the rest of a backtick fence's line; any opener `html.rs` does not know,
/// such as a fence in a quote) or whose block it shows as text ([`receiver_block`]: a spoiler on
/// any of its lines, the opening and the closing one included) or closes before the walk's with a
/// range on the lines after its close (text on receipt), and an indented block (no receiver draws
/// one) when a monospace range starts in its first line's indent or a range reaches into it from
/// the container's marker before it. The whole run of such a fence (or the indent's first byte) is
/// made inert in a copy of the body, so no part of it pairs with a later run, and the copy is
/// walked again, until no such block is left (a block can hide another), up to [`QUIET_BUDGET`]
/// bytes read: past it the blocks left stay blocks. A range a receiver does not draw (a link whose
/// address `richtext` refuses or a spoiler takes away) styles no mark. `spent` counts the bytes its
/// walks read.
fn quiet_of(text: &Text, allow: Allow, spent: &mut usize) -> Quiet {
    let body = text.body.as_str();
    let n = body.len();
    let spoiled = if text.ranges.is_empty() {
        Vec::new()
    } else {
        crate::richtext::spoiled_hrefs(text, crate::richtext::find_urls(body))
    };
    let (mut styled, mut mono, mut spoiler) = (vec![false; n], vec![false; n], vec![false; n]);
    let mut mono_starts = Vec::new();
    for r in &text.ranges {
        let drawn = match &r.kind {
            RangeKind::Link(u) => {
                is_web(u)
                    && crate::richtext::allowed_href(u.trim())
                        .is_some_and(|h| !spoiled.iter().any(|s| s == h))
            }
            _ => true,
        };
        if validate_range(body, r).is_err() || !allowed(&r.kind, allow) || !drawn {
            continue;
        }
        let (s, e) = (r.start as usize, r.start as usize + r.len as usize);
        styled[s..e].fill(true);
        match r.kind {
            RangeKind::Mono => {
                mono[s..e].fill(true);
                mono_starts.push(s);
            }
            RangeKind::Spoiler => spoiler[s..e].fill(true),
            _ => {}
        }
    }
    mono_starts.sort_unstable();
    let marks = LineMarks {
        styled: &styled,
        mono: &mono,
        spoiler: &spoiler,
    };
    let lines = body_lines(body.as_bytes());
    // What a receiver reads of the body itself (no escape reaches it), once.
    let opened = if text.ranges.is_empty() {
        Vec::new()
    } else {
        receiver_pass(body.as_bytes(), &lines, marks)
    };
    let mut copy = body.as_bytes().to_vec();
    let mut walked = 0;
    loop {
        // Only ASCII replaces ASCII: the copy stays UTF-8.
        let src = std::str::from_utf8(&copy).unwrap_or(body);
        let mut w = Work::new(src);
        let urls = bare_urls(src, &zones(src, allow, (w.mask, w.unique)));
        w.protect.extend(urls.iter().cloned());
        w.walk(allow, &urls);
        w.seal();
        walked += n.max(1);
        *spent += n.max(1);
        let inert: Vec<Range<usize>> = if text.ranges.is_empty() || walked > QUIET_BUDGET {
            Vec::new()
        } else {
            w.blocks
                .iter()
                .filter_map(|b| {
                    undrawn_block(&copy, &lines, &opened, marks, &mono_starts, b.clone())
                })
                .collect()
        };
        if inert.is_empty() {
            let mut structure = w.structure.clone();
            structure.sort_by_key(|r| (r.start, r.end));
            return Quiet {
                protect: w.protect.clone(),
                structure,
                blocks: merge_ranges(w.blocks.clone()),
                fences: merge_ranges(w.fences.clone()),
                urls: merge_ranges(urls),
                delims: merge_ranges(w.delims.clone()),
            };
        }
        // Each walk makes marks or a white space inert, so the walks end.
        for r in inert {
            copy[r].fill(b'x');
        }
    }
}

/// For the code block `block` of a walk over `body` (the walk's copy of the body): the bytes to
/// make inert when a receiver would not draw it with the ranges of `marks` ([`quiet_of`];
/// `opened`, the receiver's blocks of the body itself, [`receiver_pass`]; `mono_starts` are the
/// starts of its monospace ranges, sorted), else `None`. For a fence that is its whole run: one
/// backtick made inert would leave the others to pair as a code span with a later run.
fn undrawn_block(
    body: &[u8],
    lines: &[Range<usize>],
    opened: &[Option<Opened>],
    marks: LineMarks,
    mono_starts: &[usize],
    block: Range<usize>,
) -> Option<Range<usize>> {
    let at = block.start;
    let k = lines.partition_point(|l| l.end < at);
    let line = lines.get(k)?.clone();
    let bytes = &body[line.clone()];
    let first = (at - line.start..bytes.len())
        .find(|&i| !matches!(bytes[i], b' ' | b'\t'))
        .unwrap_or(bytes.len());
    if let Some(&c) = bytes.get(first).filter(|&&c| c == b'`' || c == b'~') {
        let run = first + bytes[first..].iter().take_while(|&&x| x == c).count();
        // Drawn only when the receiver's pass opens a block of code with this very run (not on
        // a line inside a block of its own, nor on the line that closes one), and that block
        // holds the walk's lines with a range: lines after its close are text on receipt, so a
        // range there makes the fence no block, or the writer would drop it as code.
        let drawn = opened.get(k).copied().flatten().is_some_and(|o| {
            let after = lines.get(o.last + 1).map_or(block.end, |l| l.start);
            o.run == first
                && o.code
                && !marks.styled[after.min(block.end)..block.end.min(body.len())].contains(&true)
        });
        return (!drawn).then_some(line.start + first..line.start + run);
    }
    // An indented block: its indent is the white space before `first`. Only a code span can
    // start on white space, so a monospace range that starts there takes the indent away; so
    // does a range that reaches into it from the quote's or list item's marker before it (its
    // marker, written before that mark, ends the container on the line).
    let indent = bytes[..first]
        .iter()
        .rposition(|&c| !matches!(c, b' ' | b'\t'))
        .map_or(0, |i| i + 1);
    let from = mono_starts.partition_point(|&s| s < line.start + indent);
    let edge = line.start + indent;
    let reached = indent > 0 && marks.styled[edge - 1] && marks.styled[edge];
    (indent < first
        && (reached
            || mono_starts
                .get(from)
                .is_some_and(|&s| s < line.start + first)))
    .then_some(edge..edge + 1)
}

/// The structure the writer may leave unescaped: what no piece opens before on its line (a
/// marker written in front of a list item's `*` hides it: `*** a**`).
fn standing(body: &str, structure: &[Range<usize>], ps: &[Piece]) -> Vec<Range<usize>> {
    let lines: Vec<usize> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut starts: Vec<usize> = ps.iter().map(|p| p.start).collect();
    starts.sort_unstable();
    structure
        .iter()
        .filter(|s| {
            let line = lines[lines.partition_point(|&l| l <= s.start) - 1];
            let k = starts.partition_point(|&p| p < line);
            starts.get(k).is_none_or(|&p| p > s.start)
        })
        .cloned()
        .collect()
}

/// The lines of `body` a reader takes for an indented code block once every punctuation mark of
/// the other lines is escaped, so no list, quote, heading or fence is left to hold them: a line
/// indented by four columns or more after a blank line, another such line or nothing.
fn bare_code_lines(body: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut para = false;
    for line in body.split('\n') {
        let (from, to) = (at, at + line.len());
        at = to + 1;
        let mut col = 0;
        let mut blank = true;
        for c in line.chars() {
            match c {
                ' ' => col += 1,
                '\t' => col = col / 4 * 4 + 4,
                _ => {
                    blank = false;
                    break;
                }
            }
        }
        if blank {
            para = false;
        } else if col >= 4 && !para {
            out.push(from..to);
        } else {
            para = true;
        }
    }
    out
}

/// Whether the writer's `c` stands unescaped in strict mode for `allow`, so the reader's look
/// past marker characters sees it.
fn unescaped_in_strict(c: char, allow: Allow) -> bool {
    match c {
        '*' | '_' => !(allow.bold || allow.italic),
        '~' => !allow.strike,
        _ => false,
    }
}

/// A kind as a sort key, its address borrowed.
fn kind_key(kind: &RangeKind) -> (u8, &str) {
    match kind {
        RangeKind::Link(u) => (rank(kind), u.as_str()),
        _ => (rank(kind), ""),
    }
}

/// Whether pulldown-cmark takes `c` (no letter, digit or white space) for punctuation in its
/// flanking rules (Unicode punctuation and symbols; its table is not public): asked once per
/// character, by whether `{c}*.y*` holds an emphasis.
fn cm_punct(c: char, seen: &mut HashMap<char, bool>) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    if c.is_alphanumeric() || c.is_whitespace() {
        return false;
    }
    *seen.entry(c).or_insert_with(|| {
        Parser::new(&format!("{c}*.y*")).any(|e| matches!(e, Event::Start(Tag::Emphasis)))
    })
}

/// The ranges as the writer says them.
fn pieces(text: &Text, allow: Allow, q: &Quiet, code: &[Range<usize>]) -> Vec<Piece> {
    let body = &text.body;
    let mut out: Vec<Piece> = Vec::new();
    // A link is said once per line it covers: past this many bytes of repeated destinations
    // (lines x address) a link is lost, so the output stays near the size of the input.
    let budget = (64 * 1024).max(2 * body.len());
    let mut repeated = 0usize;
    for r in &text.ranges {
        if validate_range(body, r).is_err() || !allowed(&r.kind, allow) {
            continue;
        }
        // The reader makes a link of web addresses only.
        if matches!(&r.kind, RangeKind::Link(u) if !is_web(u)) {
            continue;
        }
        let (s, e) = (r.start as usize, r.start as usize + r.len as usize);
        let mono = r.kind == RangeKind::Mono;
        let mut lines: Vec<(usize, usize)> = Vec::new();
        let mut at = s;
        for line in body[s..e].split('\n') {
            let (from, to) = (at, at + line.len());
            at = to + 1;
            let text = &body[from..to];
            let lead = if mono {
                0
            } else {
                text.len() - text.trim_start().len()
            };
            let trail = if mono {
                0
            } else {
                text.len() - text.trim_end().len()
            };
            // A code span of white space alone (`` ` ` ``) is a piece; other kinds never start
            // or end on white space.
            if from + lead < to - trail.min(to - from) && (mono || !text.trim().is_empty()) {
                lines.push((from + lead, to - trail));
            }
        }
        if let RangeKind::Link(u) = &r.kind {
            let cost = lines.len().saturating_sub(1) * (dest(u).len() + 4);
            if repeated + cost > budget {
                continue;
            }
            repeated += cost;
        }
        out.extend(lines.into_iter().map(|(start, end)| Piece {
            start,
            end,
            kind: r.kind.clone(),
        }));
    }
    // Touching or overlapping pieces of one kind (and one address) are one.
    out.sort_by(|a, b| {
        (kind_key(&a.kind), a.start, a.end).cmp(&(kind_key(&b.kind), b.start, b.end))
    });
    let mut merged: Vec<Piece> = Vec::new();
    for p in out {
        match merged.last_mut() {
            Some(m) if m.kind == p.kind && p.start <= m.end => m.end = m.end.max(p.end),
            _ => merged.push(p),
        }
    }
    // A link inside or across another cannot be said: the first (the longer at one start) stays.
    let mut links: Vec<(usize, usize)> = merged
        .iter()
        .filter(|p| matches!(p.kind, RangeKind::Link(_)))
        .map(|p| (p.start, p.end))
        .collect();
    links.sort_by_key(|&(s, e)| (s, Reverse(e)));
    let mut kept_links: Vec<(usize, usize)> = Vec::new();
    for l in links {
        if kept_links.last().is_none_or(|k| l.0 >= k.1) {
            kept_links.push(l);
        }
    }
    let mut taken = vec![false; kept_links.len()];
    let mut out: Vec<Piece> = merged
        .into_iter()
        .filter(|p| {
            if !matches!(p.kind, RangeKind::Link(_)) {
                return true;
            }
            // One piece per kept place: of two links with the same edges, the first.
            match kept_links
                .binary_search_by_key(&(p.start, Reverse(p.end)), |&(s, e)| (s, Reverse(e)))
            {
                Ok(k) if !taken[k] => {
                    taken[k] = true;
                    true
                }
                _ => false,
            }
        })
        .collect();
    // What the reader would refuse is lost as a range, and no literal marker stands for it: it
    // starts after, or ends before, a letter or digit (for emphasis and strike looking past the
    // marker characters that stay unescaped, for a spoiler right beside it, as the reader
    // looks), a bold or italic that starts with punctuation follows a character that is neither
    // white space nor punctuation, or one that ends with punctuation (a strike too) is followed
    // by one (CommonMark's flanking), or one of its edges falls inside a bare address.
    let mut seen: HashMap<char, bool> = HashMap::new();
    let b = body.as_bytes();
    let unescaped = |i: usize| unescaped_in_strict(char::from(b[i]), allow);
    let mut back_run = vec![0usize; b.len() + 1];
    for i in 1..=b.len() {
        back_run[i] = if unescaped(i - 1) {
            back_run[i - 1] + 1
        } else {
            0
        };
    }
    let mut fwd_run = vec![0usize; b.len() + 1];
    for i in (0..b.len()).rev() {
        fwd_run[i] = if unescaped(i) { fwd_run[i + 1] + 1 } else { 0 };
    }
    let before = |at: usize| body[..at].chars().next_back();
    let after = |at: usize| body[at..].chars().next();
    // Whether a marker between `outside` and `inside` (the piece's own edge character) flanks.
    let mut flanks = |outside: Option<char>, inside: Option<char>| {
        let mut punct = |c: Option<char>| c.is_some_and(|c| cm_punct(c, &mut seen));
        !punct(inside) || outside.is_none_or(char::is_whitespace) || punct(outside)
    };
    out.retain(|p| {
        let edges = match p.kind {
            RangeKind::Bold | RangeKind::Italic | RangeKind::Strike => {
                word_edge(
                    before(p.start - back_run[p.start]),
                    after(p.end + fwd_run[p.end]),
                ) && (p.kind == RangeKind::Strike || flanks(before(p.start), after(p.start)))
                    && flanks(after(p.end), before(p.end))
            }
            RangeKind::Spoiler => word_edge(before(p.start), after(p.end)),
            _ => return true,
        };
        edges && !strictly_in(&q.urls, p.start) && !strictly_in(&q.urls, p.end)
    });
    // Code blocks are written as they are: nothing inside, nothing across. But no receiver
    // draws an indented block: a piece there stays when the last writing (every mark escaped)
    // leaves its line text (it is no line of `code`, [`bare_code_lines`]).
    out.retain(|p| !on_lines(&q.blocks, p) || (!on_lines(&q.fences, p) && !on_lines(code, p)));
    // A code span is one atom: what only touches it is dropped, what holds it (or is exactly
    // it) stays. The spans, by start, not overlapping.
    let mut monos: Vec<(usize, usize)> = out
        .iter()
        .filter(|p| p.kind == RangeKind::Mono)
        .map(|p| (p.start, p.end))
        .collect();
    monos.sort_unstable();
    let mut kept: Vec<(usize, usize)> = Vec::new();
    for m in monos {
        if kept.last().is_none_or(|l| m.0 >= l.1) {
            kept.push(m);
        }
    }
    let monos = kept;
    out.retain(|p| {
        if p.kind == RangeKind::Mono {
            return monos.binary_search(&(p.start, p.end)).is_ok();
        }
        let k = monos.partition_point(|m| m.1 <= p.start);
        monos[k..].iter().take_while(|m| m.0 < p.end).all(|(s, e)| {
            let inside = p.start >= *s && p.end <= *e && (p.start, p.end) != (*s, *e);
            let holds = p.start <= *s && p.end >= *e;
            !inside && holds
        })
    });
    // Two crossing pieces (a bold, italic or strike that starts inside another and ends after
    // it) are closed and opened again at the first one's end, at once when no white space
    // follows: that needs no letter or digit on either side, and a strike among the two (a bold
    // and an italic make one `*` run that would close and open, which CommonMark's rule of three
    // refuses). Else the later one is lost.
    let marks = [RangeKind::Bold, RangeKind::Italic, RangeKind::Strike];
    let mut order: Vec<usize> = (0..out.len())
        .filter(|&i| marks.contains(&out[i].kind))
        .collect();
    order.sort_by_key(|&i| out[i].start);
    let of_kind = |k: &RangeKind| -> Vec<usize> {
        order
            .iter()
            .copied()
            .filter(|&i| out[i].kind == *k)
            .collect()
    };
    let by_kind = [of_kind(&marks[0]), of_kind(&marks[1]), of_kind(&marks[2])];
    let mut lost = vec![false; out.len()];
    for &a in &order {
        let c = out[a].end;
        if lost[a] || after(c).is_none_or(char::is_whitespace) {
            continue;
        }
        let (x, y) = (before(c), after(c));
        let star = |k: &RangeKind| *k != RangeKind::Strike;
        for list in &by_kind {
            let Some(&b) = list
                .partition_point(|&i| out[i].start < c)
                .checked_sub(1)
                .and_then(|k| list.get(k))
            else {
                continue;
            };
            let (pa, pb) = (&out[a], &out[b]);
            if lost[b] || pb.kind == pa.kind || pb.start <= pa.start || pb.end <= c {
                continue;
            }
            if !word_edge(x, y) || (star(&pa.kind) && star(&pb.kind)) {
                lost[b] = true;
            }
        }
    }
    let mut k = 0;
    out.retain(|_| {
        k += 1;
        !lost[k - 1]
    });
    out
}

/// Whether `at` is inside one of `ranges` and not at an edge of it.
fn strictly_in(ranges: &[Range<usize>], at: usize) -> bool {
    let k = ranges.partition_point(|r| r.end <= at);
    ranges.get(k).is_some_and(|r| r.start < at)
}

/// A link's address as a destination the parser reads back as the same address: a backslash
/// escaped, an `&` that would start a character reference escaped, and in `<…>` (for an address
/// with parentheses) `<` and `>` escaped too.
fn dest(url: &str) -> String {
    let pointy = url
        .chars()
        .any(|c| c.is_whitespace() || c == '(' || c == ')');
    let b = url.as_bytes();
    let mut out = String::with_capacity(url.len() + 2);
    if pointy {
        out.push('<');
    }
    for (i, c) in url.char_indices() {
        let reference = c == '&' && {
            let name = b[i + 1..]
                .iter()
                .take_while(|x| x.is_ascii_alphanumeric() || **x == b'#')
                .count();
            name > 0 && b.get(i + 1 + name) == Some(&b';')
        };
        if c == '\\' || reference || (pointy && (c == '<' || c == '>')) {
            out.push('\\');
        }
        out.push(c);
    }
    if pointy {
        out.push('>');
    }
    out
}

fn open_marker(kind: &RangeKind) -> &'static str {
    match kind {
        RangeKind::Bold => "**",
        RangeKind::Italic => "*",
        RangeKind::Strike => "~~",
        RangeKind::Spoiler => "||",
        RangeKind::Link(_) => "[",
        _ => "",
    }
}

fn close_marker(kind: &RangeKind) -> String {
    match kind {
        RangeKind::Link(url) => format!("]({})", dest(url)),
        other => open_marker(other).to_owned(),
    }
}

/// One output character: whether it is literal text (it may need an escape) or ours.
type Out = Vec<(char, bool)>;

fn push_marker(out: &mut Out, s: &str) {
    out.extend(s.chars().map(|c| (c, false)));
}

fn push_text(out: &mut Out, s: &str) {
    out.extend(s.chars().map(|c| (c, true)));
}

fn code_span(content: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in content.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    // The reader strips one space on each side only when the content is not all spaces.
    let pad = content.starts_with('`')
        || content.ends_with('`')
        || (content.starts_with(' ')
            && content.ends_with(' ')
            && !content.trim_matches(' ').is_empty());
    if pad {
        format!("{fence} {content} {fence}")
    } else {
        format!("{fence}{content}{fence}")
    }
}

/// The sweep: markers around the pieces, crossings closed and opened again (after the white
/// space that follows the cut). Text inside a quiet range is not literal: it needs no escape.
/// Also the code spans it wrote as text (sorted indices into `ps`): one that starts on the white
/// space a reopen wrote first.
fn sweep(body: &str, ps: &[Piece], quiet: &[Range<usize>]) -> (Out, Vec<usize>) {
    let mut cuts: BTreeSet<usize> = BTreeSet::from([0, body.len()]);
    for p in ps {
        cuts.insert(p.start);
        cuts.insert(p.end);
    }
    for q in quiet {
        cuts.insert(q.start.min(body.len()));
        cuts.insert(q.end.min(body.len()));
    }
    let cuts: Vec<usize> = cuts.into_iter().collect();
    let text_of = |out: &mut Out, from: usize, to: usize| {
        let seg = &body[from..to];
        if in_ranges(quiet, from) {
            push_marker(out, seg);
        } else {
            push_text(out, seg);
        }
    };
    // The pieces that open, by start (the longer first), the code spans by start, the ends.
    let mut opening: Vec<usize> = (0..ps.len())
        .filter(|&i| ps[i].kind != RangeKind::Mono)
        .collect();
    opening.sort_by_key(|&i| (ps[i].start, Reverse(ps[i].end), rank(&ps[i].kind)));
    let mut monos: Vec<usize> = (0..ps.len())
        .filter(|&i| ps[i].kind == RangeKind::Mono)
        .collect();
    monos.sort_by_key(|&i| ps[i].start);
    let ends: HashSet<usize> = opening.iter().map(|&i| ps[i].end).collect();
    let (mut oi, mut mi) = (0, 0);
    let mut out = Out::new();
    let mut skipped = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut skip_to = 0;
    // How much of the body is written.
    let mut done = 0;
    for (n, &c) in cuts.iter().enumerate() {
        if c < skip_to {
            continue;
        }
        let next = cuts.get(n + 1).copied().unwrap_or(body.len());
        // Closes: everything above the lowest range that ends here goes, the rest comes back.
        if ends.contains(&c)
            && let Some(k) = stack.iter().position(|&i| ps[i].end == c)
        {
            let mut again = Vec::new();
            while stack.len() > k {
                let top = stack.pop().expect("above k");
                push_marker(&mut out, &close_marker(&ps[top].kind));
                if ps[top].end != c {
                    again.push(top);
                }
            }
            if !again.is_empty() {
                // Nor open before white space: it goes first.
                let lead: usize = body[c..next]
                    .chars()
                    .take_while(|ch| ch.is_whitespace())
                    .map(char::len_utf8)
                    .sum();
                if lead > 0 {
                    text_of(&mut out, c, c + lead);
                    done = done.max(c + lead);
                }
            }
            for top in again.into_iter().rev() {
                push_marker(&mut out, open_marker(&ps[top].kind));
                stack.push(top);
            }
        }
        // Opens: the longer first.
        while oi < opening.len() && ps[opening[oi]].start < c {
            oi += 1;
        }
        while oi < opening.len() && ps[opening[oi]].start == c {
            push_marker(&mut out, open_marker(&ps[opening[oi]].kind));
            stack.push(opening[oi]);
            oi += 1;
        }
        while mi < monos.len() && ps[monos[mi]].start < c {
            mi += 1;
        }
        if mi < monos.len() && ps[monos[mi]].start == c {
            let m = &ps[monos[mi]];
            if done <= m.start {
                push_marker(&mut out, &code_span(&body[m.start..m.end]));
                skip_to = m.end;
                done = m.end;
                continue;
            }
            // After a reopen its white space is written already: the span is text.
            skipped.push(monos[mi]);
        }
        let from = c.max(done);
        if from < next {
            text_of(&mut out, from, next);
            done = next;
        }
    }
    // (A range that ends at the very end closed above: its end is a cut.)
    skipped.sort_unstable();
    (out, skipped)
}

/// How literal text is escaped.
#[derive(Clone, Copy)]
enum Mode {
    /// Only a backslash before punctuation.
    Lazy,
    /// Every character that is active for the chat.
    Strict(Allow),
    /// Every ASCII punctuation mark.
    All,
}

/// The output as a string, literal text escaped as `mode` says. A `!` before a link's `[` always
/// gets a backslash (it would make an image).
fn render(out: &Out, mode: Mode) -> String {
    let mut s = String::with_capacity(out.len() + 8);
    for (i, &(c, literal)) in out.iter().enumerate() {
        if literal {
            let next = out.get(i + 1);
            let next_punct = next.is_some_and(|n| n.0.is_ascii_punctuation());
            let active = match mode {
                Mode::Strict(a) => match c {
                    '\\' => true,
                    '*' | '_' => a.bold || a.italic,
                    '~' => a.strike,
                    '`' => a.mono,
                    '[' | ']' | '<' => a.link,
                    '|' => a.spoiler,
                    _ => false,
                },
                Mode::Lazy => c == '\\' && next_punct,
                Mode::All => c.is_ascii_punctuation(),
            };
            let bang = c == '!' && next == Some(&('[', false));
            if active || bang {
                s.push('\\');
            }
        }
        s.push(c);
    }
    s
}

/// The edits that take out of `body` what the composer never sends (`\r`, a control character
/// other than a line break or tab, a stray U+FFFC): what [`parse`] reads ([`clean`]).
fn unsendable(body: &str) -> Vec<Edit> {
    body.char_indices()
        .filter(|&(_, c)| c != '\n' && c != '\t' && (c.is_control() || c == MENTION_PLACEHOLDER))
        .map(|(i, c)| Edit {
            start: i,
            end: i + c.len_utf8(),
            with: String::new(),
        })
        .collect()
}

/// Whether `p` touches one of `lines` (sorted).
fn on_lines(lines: &[Range<usize>], p: &Piece) -> bool {
    let k = lines.partition_point(|l| l.end <= p.start);
    lines.get(k).is_some_and(|l| l.start < p.end)
}

/// How many bytes the writer's checks may read in all at most before it stops looking for more
/// pieces it can say ([`read_budget`]).
const READ_BUDGET: usize = 16 * 1024 * 1024;

/// The bytes the writer's checks may read for a body of `body` bytes: 1 MiB and 256 per body
/// byte, at most [`READ_BUDGET`]. A short message gets a whole search; one with many pieces that
/// cannot be said stops early, in a time that grows with its length, and keeps what it has
/// verified.
fn read_budget(body: usize) -> usize {
    READ_BUDGET.min(1024 * 1024 + 256 * body)
}

/// `text` as Markdown for the composer of a chat that carries what `allow` names: the same subset
/// [`parse`] reads, mentions as `@Name`. Reading the result gives the text back for everything
/// that fits the subset. The writings are tried in turn, and the first the reader gives the text
/// back from is the one: lazy (a backslash before punctuation), strict (every character active
/// for the chat), strict with the code spans' backticks and the autolinks' brackets escaped too,
/// and every ASCII punctuation mark escaped. What the reader sets aside as no text of its own
/// (code, link destinations, bare addresses, a list item's marker) is written without an escape
/// in the first three.
///
/// When no writing gives every piece back, the pieces are searched: a set of pieces verified to
/// read back together grows by the spoilers first, then by the other pieces, each in body order
/// (of the pieces at one place, the one written innermost first), a chunk at a time; a chunk that
/// does not read back with the set is halved, and a single piece that does not is lost. In each of
/// the two, the pieces only the last writing can say (in an indented block) come last: as one, then
/// one by one, and not at all once a kept piece stands on a line that writing makes indented code
/// (it cannot say such a piece). So a spoiler is never pushed out by another kind, and no piece by
/// one only the last writing can say. So one range that cannot be said costs only itself, and what
/// is returned always reads back as the body with exactly the ranges of the pieces kept. Each set
/// is written with the [`Quiet`] of the body read with that set's ranges alone (a range left out
/// can leave a block that the full text's ranges undid), and a writing either gives back every
/// piece of its set or is not taken. The search stops adding once its checks have read
/// [`read_budget`] bytes. With no piece kept, the writing of no piece (every mark escaped and no
/// range at the latest, which always reads back as the body), so a text the others cannot say
/// keeps its words and loses its ranges.
pub fn to_markdown(text: &Text, names: &dyn Names, allow: Allow) -> String {
    written(text, names, allow).0
}

/// [`to_markdown`]'s Markdown and the bytes its checks read.
fn written(text: &Text, names: &dyn Names, allow: Allow) -> (String, usize) {
    let shown = prefill_form(text, names).0;
    let q = quiet_of(&shown, allow, &mut 0);
    let code = bare_code_lines(&shown.body);
    let ps = pieces(&shown, allow, &q, &code);
    // The body read with no range: what a set of no pieces, or any set of a body with no block,
    // is written with (only a block's opening line reads the ranges).
    let bare = quiet_of(
        &Text {
            body: shown.body.clone(),
            ranges: Vec::new(),
        },
        allow,
        &mut 0,
    );
    let write = |set: &[Piece], spent: &mut usize| {
        if set.is_empty() || bare.blocks.is_empty() {
            return writings(&shown, set, &bare, &code, allow, spent);
        }
        let own = Text {
            body: shown.body.clone(),
            ranges: set
                .iter()
                .map(|p| TextRange {
                    start: p.start as u32,
                    len: (p.end - p.start) as u32,
                    kind: p.kind.clone(),
                })
                .collect(),
        };
        let q = quiet_of(&own, allow, spent);
        writings(&shown, set, &q, &code, allow, spent)
    };
    let mut search = Search {
        ps: &ps,
        kept: Vec::new(),
        md: None,
        spent: 0,
        budget: read_budget(shown.body.len()),
        write,
    };
    let all: Vec<usize> = (0..ps.len()).collect();
    if let Some(md) = search.attempt(&all) {
        return (md, search.spent);
    }
    let mut order = all;
    order.sort_by_key(|&i| {
        let p = &ps[i];
        (
            p.start,
            p.end,
            p.kind != RangeKind::Mono,
            Reverse(rank(&p.kind)),
        )
    });
    // Privacy first: the spoilers, then the other pieces, each in body order; within each, the
    // pieces only the last writing can say (in an indented block, `pieces` left none in a fence)
    // come after the others. So a piece is never pushed out by one of a less important kind, nor
    // by one only the last writing can say.
    let last_only = |i: &usize| on_lines(&q.blocks, &ps[*i]);
    let spoiler = |i: &usize| ps[*i].kind == RangeKind::Spoiler;
    let group = |s: bool, l: bool| -> Vec<usize> {
        order
            .iter()
            .copied()
            .filter(|i| spoiler(i) == s && last_only(i) == l)
            .collect()
    };
    for (s, l) in [(true, false), (true, true), (false, false), (false, true)] {
        let chunk = group(s, l);
        if !l {
            // The kept pieces and the whole chunk are all the pieces: known not to read back.
            let failed = search.kept.len() + chunk.len() == ps.len();
            search.add(&chunk, failed);
            continue;
        }
        // The last writing cannot say a piece on a line that is then indented code, so with one
        // kept, no piece of these reads back: they are lost.
        if chunk.is_empty() || search.kept.iter().any(|&i| on_lines(&code, &ps[i])) {
            continue;
        }
        // As one, then one by one.
        if search.kept.len() + chunk.len() < ps.len() && search.grow(&chunk) {
            continue;
        }
        for &i in &chunk {
            if search.spent > search.budget {
                break;
            }
            search.grow(&[i]);
        }
    }
    if let Some(md) = search.md.take() {
        return (md, search.spent);
    }
    if let Some(md) = search.attempt(&[]) {
        return (md, search.spent);
    }
    // Not reached: the writings of no piece end in this one, and it always reads back as the
    // body. Every ASCII punctuation mark outside the bare code lines is escaped, so the reader
    // finds no span, link, autolink, bare address, entity, spoiler or HTML, and no list, quote,
    // heading, fence or break that could hold or end a line; the bare code lines are then
    // indented code, which it keeps as typed; every other escape loses its backslash, since
    // `Work::fence_escapes` keeps one only before a run (or the marker of one) not escaped mark by
    // mark; and `prefill_form` took out what cannot be sent. The reader's end cut is in the
    // body the check expects. `all_writing_of_no_piece_reads_back_property` checks it.
    (
        render(&sweep(&shown.body, &[], &code).0, Mode::All),
        search.spent,
    )
}

/// The writer's search for the pieces it can say ([`to_markdown`]).
struct Search<'a, W: FnMut(&[Piece], &mut usize) -> Option<String>> {
    ps: &'a [Piece],
    /// The pieces verified to read back together (indices into `ps`, ascending), and their
    /// Markdown.
    kept: Vec<usize>,
    md: Option<String>,
    /// Bytes read by the checks so far.
    spent: usize,
    /// Past this many bytes read, no chunk is tried any more ([`read_budget`]).
    budget: usize,
    /// The writings of a set of pieces: the first that reads back.
    write: W,
}

impl<W: FnMut(&[Piece], &mut usize) -> Option<String>> Search<'_, W> {
    /// The Markdown of the pieces `set` (indices, ascending) if one writing reads back.
    fn attempt(&mut self, set: &[usize]) -> Option<String> {
        let pieces: Vec<Piece> = set.iter().map(|&i| self.ps[i].clone()).collect();
        (self.write)(&pieces, &mut self.spent)
    }

    /// Keeps `chunk` with the kept pieces if they read back together; whether they did.
    fn grow(&mut self, chunk: &[usize]) -> bool {
        let mut set: Vec<usize> = self.kept.iter().chain(chunk).copied().collect();
        set.sort_unstable();
        let Some(md) = self.attempt(&set) else {
            return false;
        };
        self.kept = set;
        self.md = Some(md);
        true
    }

    /// Adds what of `chunk` reads back together with the kept pieces. `failed`: the kept pieces
    /// and the whole chunk are known not to read back.
    fn add(&mut self, chunk: &[usize], failed: bool) {
        if chunk.is_empty() || self.spent > self.budget {
            return;
        }
        if !failed && self.grow(chunk) {
            return;
        }
        if chunk.len() == 1 {
            return;
        }
        let (left, right) = chunk.split_at(chunk.len() / 2);
        let before = self.kept.len();
        self.add(left, false);
        // All of the left half kept: the kept pieces and the right half are the set that failed.
        let whole = self.kept.len() == before + left.len();
        self.add(right, whole);
    }
}

/// The writings of [`to_markdown`] for the pieces `ps` with `q`, the [`Quiet`] of the body read
/// with their ranges: the first that reads back as they say, or `None`; never one that leaves a
/// piece out. `spent` counts the bytes read.
fn writings(
    shown: &Text,
    ps: &[Piece],
    q: &Quiet,
    code: &[Range<usize>],
    allow: Allow,
    spent: &mut usize,
) -> Option<String> {
    // A piece in a block the receiver draws (a fence) cannot be said. One in an indented block
    // (no receiver draws one) only by the last writing, which escapes what may hold the block
    // there (a quote's heading before it): the others write it as code.
    if ps.iter().any(|p| on_lines(&q.fences, p)) {
        return None;
    }
    let indented = ps.iter().any(|p| on_lines(&q.blocks, p));
    let body = shown.body.as_str();
    let mut read = |md: &str| {
        *spent += md.len();
        parse(md, allow).map(joined)
    };
    // What the reader should give back: the pieces but the code spans written as text.
    let want = |ps: &[Piece], skipped: &[usize]| joined(expected(shown, ps, skipped));
    if !indented {
        let structure = standing(body, &q.structure, ps);
        let quiet = merge_ranges(
            q.protect
                .iter()
                .cloned()
                .chain(structure.iter().cloned())
                .collect(),
        );
        let (out, skipped) = sweep(body, ps, &quiet);
        let expect = want(ps, &skipped);
        let lazy = render(&out, Mode::Lazy);
        if expect.body.trim().is_empty() || read(&lazy).as_ref() == Some(&expect) {
            return Some(lazy);
        }
        // Something in the text would act as markup: every active character gets a backslash.
        let strict = render(&out, Mode::Strict(allow));
        if read(&strict).as_ref() == Some(&expect) {
            return Some(strict);
        }
        // A code span or an autolink the reader would take as markup is escaped too.
        let open = merge_ranges(
            subtract(&quiet, &q.delims)
                .into_iter()
                .chain(structure)
                .collect(),
        );
        let (out, skipped) = sweep(body, ps, &open);
        let opened = render(&out, Mode::Strict(allow));
        if read(&opened).as_ref() == Some(&want(ps, &skipped)) {
            return Some(opened);
        }
    }
    // Every punctuation mark escaped, but on the lines that are then indented code: it cannot say
    // a piece there, so a set with one has no such writing.
    if ps.iter().any(|p| on_lines(code, p)) {
        return None;
    }
    let (out, skipped) = sweep(body, ps, code);
    let all = render(&out, Mode::All);
    (read(&all).as_ref() == Some(&want(ps, &skipped))).then_some(all)
}

/// `text` with its ranges as they look: no white space at the edges of one (but monospace), and
/// ranges of one kind (and one address) that overlap, touch or have only white space between
/// them (but monospace) as one. The reader may give `**a****b**`'s halves, or a range that the
/// writer closed and opened again after white space, where the writer had one range.
pub(crate) fn joined(mut text: Text) -> Text {
    let body = text.body.as_str();
    let mut ranges: Vec<(usize, usize, RangeKind)> = Vec::new();
    for r in &text.ranges {
        let (mut s, mut e) = (r.start as usize, r.start as usize + r.len as usize);
        if body.get(s..e).is_none() {
            continue;
        }
        if r.kind != RangeKind::Mono {
            let seg = &body[s..e];
            s += seg.len() - seg.trim_start().len();
            e -= seg.len() - seg.trim_end().len();
        }
        if s < e {
            ranges.push((s, e, r.kind.clone()));
        }
    }
    ranges.sort_by(|a, b| (kind_key(&a.2), a.0, a.1).cmp(&(kind_key(&b.2), b.0, b.1)));
    let mut out: Vec<(usize, usize, RangeKind)> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(m)
                if m.2 == r.2
                    && !matches!(r.2, RangeKind::Mention(_) | RangeKind::MentionAll)
                    && (r.0 <= m.1
                        || (r.2 != RangeKind::Mono && body[m.1..r.0].trim().is_empty())) =>
            {
                m.1 = m.1.max(r.1);
            }
            _ => out.push(r),
        }
    }
    text.ranges = out
        .into_iter()
        .map(|(s, e, kind)| TextRange {
            start: s as u32,
            len: (e - s) as u32,
            kind,
        })
        .collect();
    sort_ranges(&mut text.ranges);
    text
}

/// What reading the Markdown of `shown` should give back: the pieces `ps` but `skipped` (sorted
/// indices).
fn expected(shown: &Text, ps: &[Piece], skipped: &[usize]) -> Text {
    let mut body = shown.body.clone();
    let kept = body.trim_end().len();
    body.truncate(kept);
    let mut ranges: Vec<TextRange> = ps
        .iter()
        .enumerate()
        .filter(|(i, p)| p.start < kept && skipped.binary_search(i).is_err())
        .map(|(_, p)| TextRange {
            start: p.start as u32,
            len: (p.end.min(kept) - p.start) as u32,
            kind: p.kind.clone(),
        })
        .collect();
    sort_ranges(&mut ranges);
    Text { body, ranges }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::NameMap;
    use kourier_model::UserId;
    use std::collections::BTreeMap;

    fn p(s: &str) -> Text {
        parse(s, Allow::ALL).expect("some text")
    }

    fn r(start: u32, len: u32, kind: RangeKind) -> TextRange {
        TextRange { start, len, kind }
    }

    fn text(body: &str, ranges: Vec<TextRange>) -> Text {
        Text {
            body: body.to_owned(),
            ranges,
        }
    }

    #[test]
    fn bold_italic_strike_and_mono() {
        assert_eq!(
            p("a **b** *c* ~~d~~ `e`"),
            text(
                "a b c d e",
                vec![
                    r(2, 1, RangeKind::Bold),
                    r(4, 1, RangeKind::Italic),
                    r(6, 1, RangeKind::Strike),
                    r(8, 1, RangeKind::Mono),
                ]
            )
        );
        assert_eq!(
            p("__b__ _i_"),
            text(
                "b i",
                vec![r(0, 1, RangeKind::Bold), r(2, 1, RangeKind::Italic)]
            )
        );
    }

    #[test]
    fn nested_triple_marker_is_bold_and_italic_over_the_same_text() {
        let t = p("***both***");
        assert_eq!(t.body, "both");
        assert_eq!(
            t.ranges,
            vec![r(0, 4, RangeKind::Bold), r(0, 4, RangeKind::Italic)]
        );
    }

    #[test]
    fn code_inside_bold_and_markers_inside_code_stay() {
        let t = p("**bold with `code` inside**");
        assert_eq!(t.body, "bold with code inside");
        assert_eq!(
            t.ranges,
            vec![r(0, 21, RangeKind::Bold), r(10, 4, RangeKind::Mono)]
        );
        let t = p("see `a **not** *bold* ||x||` ok");
        assert_eq!(t.body, "see a **not** *bold* ||x|| ok");
        assert_eq!(t.ranges, vec![r(4, 22, RangeKind::Mono)]);
    }

    #[test]
    fn code_span_strips_one_pair_of_spaces_and_keeps_inner_backticks() {
        let t = p("`` a`b ``");
        assert_eq!(t.body, "a`b");
        assert_eq!(t.ranges, vec![r(0, 3, RangeKind::Mono)]);
    }

    #[test]
    fn an_unclosed_marker_stays_text() {
        assert_eq!(p("**oops and *this"), text("**oops and *this", vec![]));
        assert_eq!(p("`open"), text("`open", vec![]));
        assert_eq!(p("||open"), text("||open", vec![]));
        assert_eq!(p("~~open"), text("~~open", vec![]));
    }

    #[test]
    fn words_with_marker_characters_stay_plain() {
        for s in [
            "snake_case_name",
            "2*3*4",
            "a*b*c",
            "file_name.rs",
            "x = a * b * c",
            "MAX_VALUE_IN_HERE and my_var_1",
        ] {
            let t = p(s);
            assert!(t.ranges.is_empty(), "{s}: {:?}", t.ranges);
            assert_eq!(t.body, s);
        }
    }

    #[test]
    fn links_need_http_or_https() {
        let t = p("see [the docs](https://example.org/a_b) now");
        assert_eq!(t.body, "see the docs now");
        assert_eq!(
            t.ranges,
            vec![r(4, 8, RangeKind::Link("https://example.org/a_b".into()))]
        );
        let t = p("[x](HTTP://a.b)");
        assert_eq!(
            t.ranges,
            vec![r(0, 1, RangeKind::Link("HTTP://a.b".into()))]
        );
        for s in [
            "[x](ftp://a.b)",
            "[x](javascript:alert(1))",
            "[x](/relative)",
            "[x](mailto:a@b.c)",
            "![img](https://a.b/i.png)",
            "[ref][1]\n\n[1]: https://a.b",
        ] {
            let t = p(s);
            assert!(t.ranges.is_empty(), "{s}");
            assert!(t.body.starts_with(&s[..s.len().min(4)]));
        }
        assert_eq!(p("[x](ftp://a.b)").body, "[x](ftp://a.b)");
    }

    #[test]
    fn a_link_with_styled_text_and_an_autolink() {
        let t = p("[a *b*](https://x.y)");
        assert_eq!(t.body, "a b");
        assert_eq!(
            t.ranges,
            vec![
                r(0, 3, RangeKind::Link("https://x.y".into())),
                r(2, 1, RangeKind::Italic)
            ]
        );
        let t = p("go <https://example.org/p?q=1> now");
        assert_eq!(t.body, "go https://example.org/p?q=1 now");
        assert_eq!(
            t.ranges,
            vec![r(
                3,
                25,
                RangeKind::Link("https://example.org/p?q=1".into())
            )]
        );
        assert_eq!(p("<mailto:a@b.c>").ranges.len(), 0);
        assert_eq!(p("<b>bold</b> *x*").body, "<b>bold</b> x");
    }

    #[test]
    fn spoilers_are_a_pass_over_the_text_not_code() {
        let t = p("a ||secret|| b");
        assert_eq!(t.body, "a secret b");
        assert_eq!(t.ranges, vec![r(2, 6, RangeKind::Spoiler)]);
        let t = p("||**hid**|| and `||no||`");
        assert_eq!(t.body, "hid and ||no||");
        assert_eq!(
            t.ranges,
            vec![
                r(0, 3, RangeKind::Bold),
                r(0, 3, RangeKind::Spoiler),
                r(8, 6, RangeKind::Mono)
            ]
        );
        // Code talk.
        for s in ["if (a || b) and (c || d)", "x ||y", "a|| b ||c", "|||x|||"] {
            assert!(p(s).ranges.is_empty(), "{s}");
            assert_eq!(p(s).body, s);
        }
        // No blank line inside.
        assert!(p("||a\n\nb||").ranges.is_empty());
        assert_eq!(p("||a\nb||").ranges, vec![r(0, 3, RangeKind::Spoiler)]);
    }

    #[test]
    fn code_blocks_go_as_typed_with_no_range() {
        let src = "```rust\nfn main() { let a = **b**; }\n```";
        let t = p(src);
        assert_eq!(t.body, src);
        assert!(t.ranges.is_empty());
        // Text before and after a fence.
        let src = "look **here**:\n```py\nx = a*b*c\n```\nand `that` ||one||";
        let t = p(src);
        assert_eq!(t.body, "look here:\n```py\nx = a*b*c\n```\nand that one");
        assert_eq!(
            t.ranges,
            vec![
                r(5, 4, RangeKind::Bold),
                r(t.body.len() as u32 - 8, 4, RangeKind::Mono),
                r(t.body.len() as u32 - 3, 3, RangeKind::Spoiler),
            ]
        );
        // An indented block and a tilde fence.
        let src = "intro\n\n    **x** = 1\n\n~~~\n*y*\n~~~";
        let t = p(src);
        assert_eq!(t.body, src);
        assert!(t.ranges.is_empty());
        // A spoiler never reaches into a block.
        let t = p("||a\n```\nb\n```\nc||");
        assert!(t.ranges.is_empty());
    }

    #[test]
    fn the_structure_of_the_source_is_kept_as_typed() {
        let src =
            "# Title\n\n- one **a**\n- two\n\n1. first\n2. second\n\n> quote *q*\n\nline  \nbreak";
        let t = p(src);
        assert_eq!(
            t.body,
            "# Title\n\n- one a\n- two\n\n1. first\n2. second\n\n> quote q\n\nline  \nbreak"
        );
        assert_eq!(t.ranges.len(), 2);
    }

    #[test]
    fn escapes_lose_their_backslash_outside_code() {
        let t = p(r"\*not italic\* and \\ and \a and `\*`");
        assert_eq!(t.body, r"*not italic* and \ and \a and \*");
        assert_eq!(
            t.ranges,
            vec![r(t.body.len() as u32 - 2, 2, RangeKind::Mono)]
        );
        assert_eq!(p(r"1\. a").body, "1. a");
    }

    #[test]
    fn html_is_text_and_cannot_swallow_lines() {
        let t = p("<div>\n**x** </div>");
        assert_eq!(t.body, "<div>\nx </div>");
        assert_eq!(t.ranges, vec![r(6, 1, RangeKind::Bold)]);
    }

    #[test]
    fn offsets_count_bytes_of_cyrillic_and_emoji() {
        let t = p("Привіт **світе** 😀 *ще* `код`");
        assert_eq!(t.body, "Привіт світе 😀 ще код");
        let slice = |r: &TextRange| &t.body[r.start as usize..(r.start + r.len) as usize];
        let got: Vec<(&str, RangeKind)> = t
            .ranges
            .iter()
            .map(|x| (slice(x), x.kind.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("світе", RangeKind::Bold),
                ("ще", RangeKind::Italic),
                ("код", RangeKind::Mono)
            ]
        );
        let t = p("😀**😀**😀");
        assert!(t.ranges.is_empty() || t.body == "😀😀😀");
    }

    #[test]
    fn normalisation_is_the_composers() {
        assert_eq!(parse("  \n ", Allow::ALL), None);
        assert_eq!(parse("\u{FFFC}\u{7}", Allow::ALL), None);
        let t = p("a\r\n**b**\u{FFFC}\u{7}   \n");
        assert_eq!(t.body, "a\nb");
        assert_eq!(t.ranges, vec![r(2, 1, RangeKind::Bold)]);
        assert_eq!(p("  lead").body, "  lead");
        // Only a marker pair of nothing.
        assert_eq!(parse("****", Allow::ALL).unwrap().body, "****");
    }

    #[test]
    fn a_message_that_is_only_a_fenced_block() {
        let src = "```\nonly code\n```";
        assert_eq!(p(src), text(src, vec![]));
        let src = "```js\nlet a = 1;";
        assert_eq!(p(src).body, src);
    }

    #[test]
    fn a_kind_the_chat_cannot_carry_stays_as_typed() {
        let allow = Allow {
            bold: false,
            link: false,
            ..Allow::ALL
        };
        let t = parse("**b** *i* [x](https://a.b) `m`", allow).unwrap();
        assert_eq!(t.body, "**b** i [x](https://a.b) m");
        assert_eq!(
            t.ranges,
            vec![r(6, 1, RangeKind::Italic), r(25, 1, RangeKind::Mono)]
        );
        let none = parse("**b** `m` ||s||", Allow::NONE).unwrap();
        assert_eq!(none, text("**b** `m` ||s||", vec![]));
    }

    #[test]
    fn allow_follows_the_features_of_the_chat() {
        use kourier_model::features::Support;
        let mut f = ConversationFeatures::default();
        f.formatting.insert(FormatKind::Bold, Support::Full);
        f.formatting.insert(FormatKind::Mono, Support::Dropped);
        let a = Allow::of(&f);
        assert!(a.bold && !a.mono && !a.italic && !a.link);
    }

    // ---- Text to Markdown

    fn names() -> NameMap {
        let mut n = NameMap::default();
        n.insert(
            UserId::from_parts("signal", "u1").unwrap(),
            "Ari".to_owned(),
        );
        n
    }

    fn back(t: &Text) -> String {
        to_markdown(t, &names(), Allow::ALL)
    }

    #[test]
    fn writes_what_it_reads() {
        let t = text(
            "a b c d e",
            vec![
                r(2, 1, RangeKind::Bold),
                r(4, 1, RangeKind::Italic),
                r(6, 1, RangeKind::Strike),
                r(8, 1, RangeKind::Mono),
            ],
        );
        assert_eq!(back(&t), "a **b** *c* ~~d~~ `e`");
    }

    #[test]
    fn round_trips_for_the_supported_subset() {
        for src in [
            "plain",
            "a **b** *c* ~~d~~ `e` ||f||",
            "***both*** and **bold with `code` inside**",
            "[a *b*](https://x.y/z_1) and <https://example.org>",
            "```rust\nlet a = **b**;\n```\ntext **after**",
            "# Title\n\n- one **a**\n- two\n\n> q *x*",
            "Привіт **світе** 😀 `код` ||тс||",
            "snake_case_name 2*3*4 and \\*star\\*",
            "a\\\\*b",
            "`` a`b ``",
            "||**x** `y`||",
            "**line one\nline two**",
        ] {
            let t1 = p(src);
            let md = back(&t1);
            let t2 = p(&md);
            assert_eq!(t1.body.is_empty(), t2.body.is_empty());
            // A second round gives the same text: Markdown -> Text -> Markdown -> Text.
            let md2 = back(&t2);
            let t3 = p(&md2);
            assert_eq!(t2, t3, "{src} -> {md} -> {md2}");
            // And the first text is what the second says, except a range over a line end,
            // which is said line by line.
            if !src.contains("line one") {
                assert_eq!(t1, t2, "{src} -> {md}");
            }
        }
    }

    #[test]
    fn a_range_over_lines_is_said_line_by_line() {
        let t1 = p("**line one\nline two**");
        assert_eq!(t1.ranges, vec![r(0, 17, RangeKind::Bold)]);
        assert_eq!(back(&t1), "**line one**\n**line two**");
    }

    #[test]
    fn mentions_are_written_out_and_put_back() {
        let user = UserId::from_parts("signal", "u1").unwrap();
        let original = text(
            "hi \u{FFFC} and you",
            vec![
                r(3, 3, RangeKind::Mention(user.clone())),
                r(11, 3, RangeKind::Bold),
            ],
        );
        let md = back(&original);
        assert_eq!(md, "hi @Ari and **you**");
        // Saved unchanged: the mention is back.
        let typed = p(&md);
        let again = with_mentions_of(typed, &original, &names());
        assert_eq!(again.body, original.body);
        assert!(
            again
                .ranges
                .contains(&r(3, 3, RangeKind::Mention(user.clone())))
        );
        assert!(again.ranges.contains(&r(11, 3, RangeKind::Bold)));
        // The name was changed: plain text.
        let typed = p("hi @Ar and you");
        let again = with_mentions_of(typed, &original, &names());
        assert_eq!(again.body, "hi @Ar and you");
        assert!(again.ranges.is_empty());
        // Text before it grew.
        let typed = p("well, hi @Ari");
        let again = with_mentions_of(typed, &original, &names());
        assert_eq!(again.body, "well, hi \u{FFFC}");
        assert_eq!(again.ranges, vec![r(9, 3, RangeKind::Mention(user))]);
    }

    #[test]
    fn what_cannot_be_said_in_the_subset_is_dropped() {
        // Bold inside a word has no Markdown here.
        let t = text("abcdef", vec![r(2, 2, RangeKind::Bold)]);
        let md = back(&t);
        assert_eq!(p(&md).body.replace('*', ""), "abcdef");
        assert!(p(&md).ranges.is_empty());
    }

    // ---- regression tests of the adversarial check (the finding's id above each)

    fn link_url(t: &Text, n: usize) -> String {
        match &t.ranges[n].kind {
            RangeKind::Link(u) => u.clone(),
            other => panic!("not a link: {other:?}"),
        }
    }

    // offsets-spoiler-escaped-pipe-joins-run, roundtrip-spoiler-escaped-pipe-joins-marker-run
    #[test]
    fn an_escaped_pipe_is_no_part_of_a_run_of_pipes() {
        let t = p("\\|||a||");
        assert_eq!(t, text("|a", vec![r(1, 1, RangeKind::Spoiler)]));
        let t = p("||a\\|||");
        assert_eq!(t, text("a|", vec![r(0, 2, RangeKind::Spoiler)]));
    }

    // offsets-roundtrip-spoiler-with-edge-pipe, roundtrip-spoiler-escaped-pipe-joins-marker-run
    #[test]
    fn a_spoiler_with_a_pipe_at_its_edge_round_trips() {
        for t in [
            text("a|", vec![r(0, 2, RangeKind::Spoiler)]),
            text("|a", vec![r(1, 1, RangeKind::Spoiler)]),
        ] {
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
    }

    // semantics-spoiler-mid-word
    #[test]
    fn a_spoiler_needs_word_edges() {
        assert_eq!(p("x = a||b||c;"), text("x = a||b||c;", vec![]));
        assert_eq!(p("x ||b|| c").ranges, vec![r(2, 1, RangeKind::Spoiler)]);
        assert_eq!(p("(||b||)").ranges, vec![r(1, 1, RangeKind::Spoiler)]);
    }

    // offsets-quadratic-spoiler-scan
    #[test]
    fn a_long_text_of_pipe_runs_is_read_in_time() {
        let src = format!("||a{}", "\nb ||".repeat(30_000));
        let start = std::time::Instant::now();
        let t = p(&src);
        assert_eq!(t.body.len(), src.len());
        // Generous: it took 61 s before the fix and well under a second after.
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        // Many code spans and escapes are as quick.
        let many = "`a` \\* ".repeat(20_000);
        let start = std::time::Instant::now();
        let _ = p(&many);
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }

    // offsets-link-url-lt-masked, roundtrip-mask-html-rewrites-link-url, semantics-link-url-gets-masked-lt
    #[test]
    fn a_link_keeps_its_less_than_sign() {
        let t = p("[a](https://x.y/a<b)");
        assert_eq!(t.body, "a");
        assert_eq!(link_url(&t, 0), "https://x.y/a<b");
        let t = p("[t](https://a.b/?q=<x>)");
        assert_eq!(link_url(&t, 0), "https://a.b/?q=<x>");
        let t = p("see [q](https://logs.example/?q=status<500)");
        assert_eq!(t.body, "see q");
        assert_eq!(link_url(&t, 0), "https://logs.example/?q=status<500");
        // And it round-trips.
        let t = text(
            "t",
            vec![r(0, 1, RangeKind::Link("https://a.b/?q=<x>".into()))],
        );
        let again = p(&back(&t));
        assert_eq!(link_url(&again, 0), "https://a.b/?q=<x>");
        // An escape in the destination is the parser's own.
        let t = p("[t](https://a.b/x\\_y)");
        assert_eq!(link_url(&t, 0), "https://a.b/x_y");
    }

    // offsets-strong-in-emphasis-inside-word, semantics-triple-star-after-letter
    #[test]
    fn a_nested_span_looks_past_the_markers_of_the_outer_one() {
        for s in ["a***b***", "foo***bar***", "x_**y**_"] {
            let t = p(s);
            assert!(t.ranges.is_empty(), "{s}: {:?}", t.ranges);
            assert_eq!(t.body, s);
        }
        let t = p("a ***b***");
        assert_eq!(t.ranges.len(), 2);
    }

    // semantics-mono-mid-word
    #[test]
    fn a_code_span_may_sit_inside_a_word() {
        let t = p("returns `Result`s here");
        assert_eq!(t.body, "returns Results here");
        assert_eq!(t.ranges, vec![r(8, 6, RangeKind::Mono)]);
    }

    // semantics-bare-url-dunder-segment
    #[test]
    fn a_bare_address_keeps_its_markers() {
        let s = "see https://github.com/psf/requests/blob/main/src/requests/__init__.py";
        assert_eq!(p(s), text(s, vec![]));
        let s = "see (https://x.y/__a__) now";
        assert_eq!(p(s), text(s, vec![]), "an unbalanced ) is not part of it");
        let s = "https://x.y/a_b_c, and *it*";
        let t = p(s);
        assert_eq!(t.body, "https://x.y/a_b_c, and it");
        assert_eq!(t.ranges, vec![r(23, 2, RangeKind::Italic)]);
        // A backslash and pipes inside it stay.
        let s = "see https://x.y/a\\b||c||d now";
        assert_eq!(p(s).body, s);
    }

    // semantics-bare-url-dunder-segment (where the address ends)
    #[test]
    fn a_bare_address_ends_where_gfm_ends_it() {
        let t = p("**see https://x.y**");
        assert_eq!(t.body, "see https://x.y");
        assert_eq!(t.ranges, vec![r(0, 15, RangeKind::Bold)]);
        let t = p("_https://x.y/a_");
        assert_eq!(t.body, "https://x.y/a");
        assert_eq!(t.ranges, vec![r(0, 13, RangeKind::Italic)]);
        // Balanced parentheses stay part of it.
        let s = "https://x.y/a_(b)_c";
        assert_eq!(p(s), text(s, vec![]));
        // After something that is not a break, it is no address.
        let t = p("ab_https://x.y_cd_ and _e_");
        assert_eq!(t.ranges.len(), 1, "{:?}", t.ranges);
        // Never a link range.
        assert!(p("see https://x.y now").ranges.is_empty());
    }

    // interop-autolink-backslash-cut-when-links-off
    #[test]
    fn a_refused_autolink_stays_as_typed() {
        let off = Allow {
            link: false,
            ..Allow::ALL
        };
        let s = "see <https://a.b/x\\_y> now";
        let t = parse(s, off).unwrap();
        assert_eq!(t, text(s, vec![]));
        // Allowed: the address, a link, its backslash its own.
        let t = p("see <https://a.b/x\\_y>");
        assert_eq!(t.body, "see https://a.b/x\\_y");
    }

    // offsets-mentions-prefix-match, roundtrip-mention-label-prefix-match, semantics-mention-prefix-of-longer-name
    #[test]
    fn a_mention_label_is_a_word_of_its_own() {
        let user = UserId::from_parts("signal", "u1").unwrap();
        let original = text(
            "hi \u{FFFC}",
            vec![r(3, 3, RangeKind::Mention(user.clone()))],
        );
        let again = with_mentions_of(p("hi @Arina"), &original, &names());
        assert_eq!(again, text("hi @Arina", vec![]));
        let original = text(
            "@Arianna and \u{FFFC}",
            vec![r(13, 3, RangeKind::Mention(user.clone()))],
        );
        let md = back(&original);
        assert_eq!(md, "@Arianna and @Ari");
        let again = with_mentions_of(p(&md), &original, &names());
        assert_eq!(again, original);
        let again = with_mentions_of(
            p("hi @Arianna and you"),
            &text(
                "hi \u{FFFC} and you",
                vec![r(3, 3, RangeKind::Mention(user))],
            ),
            &names(),
        );
        assert_eq!(again.body, "hi @Arianna and you");
        assert!(again.ranges.is_empty());
    }

    // offsets-mentions-range-inside-label-misplaced
    #[test]
    fn a_mention_label_cut_by_a_range_edge_stays_plain() {
        let user = UserId::from_parts("signal", "u1").unwrap();
        let mut n = NameMap::default();
        n.insert(user.clone(), "Ari Bo".to_owned());
        let original = text("\u{FFFC} xyz", vec![r(0, 3, RangeKind::Mention(user))]);
        let typed = p("@Ari **Bo xyz**");
        assert_eq!(typed.ranges, vec![r(5, 6, RangeKind::Bold)]);
        let out = with_mentions_of(typed.clone(), &original, &n);
        assert_eq!(out, typed);
    }

    // roundtrip-edit-same-check-is-order-sensitive
    #[test]
    fn a_saved_mention_text_equals_its_original_whatever_the_order() {
        let user = UserId::from_parts("signal", "u1").unwrap();
        let original = text(
            "hi \u{FFFC} and you",
            vec![
                r(3, 3, RangeKind::Mention(user.clone())),
                r(11, 3, RangeKind::Bold),
            ],
        );
        let new = with_mentions_of(p(&back(&original)), &original, &names());
        assert!(same_text(&new, &original), "{new:?}");
        // The ranges are in the order of the text.
        let starts: Vec<u32> = new.ranges.iter().map(|x| x.start).collect();
        assert_eq!(starts, vec![3, 11]);
    }

    // roundtrip-mono-equal-range-dropped
    #[test]
    fn a_range_exactly_over_a_code_span_is_kept_around_it() {
        for src in [
            "see [`code`](https://x.y) now",
            "run **`cargo build`** now",
            "||`secret`||",
        ] {
            let t = p(src);
            let md = back(&t);
            assert_eq!(p(&md), t, "{src} -> {md}");
        }
        assert_eq!(back(&p("||`secret`||")), "||`secret`||");
    }

    // offsets-roundtrip-adjacent-monos, roundtrip-adjacent-mono-spans-merge
    #[test]
    fn touching_ranges_of_one_kind_are_written_as_one() {
        let t = text(
            "foo()",
            vec![r(0, 3, RangeKind::Mono), r(3, 2, RangeKind::Mono)],
        );
        assert_eq!(back(&t), "`foo()`");
        let t = text(
            "x foo() y",
            vec![r(2, 3, RangeKind::Mono), r(5, 2, RangeKind::Mono)],
        );
        let md = back(&t);
        assert_eq!(p(&md), text("x foo() y", vec![r(2, 5, RangeKind::Mono)]));
        let t = text(
            "abcd",
            vec![r(0, 2, RangeKind::Bold), r(2, 2, RangeKind::Bold)],
        );
        assert_eq!(back(&t), "**abcd**");
    }

    // offsets-roundtrip-crossing-reopen-before-space, roundtrip-crossing-reopen-before-space
    #[test]
    fn a_crossing_opens_again_after_the_white_space() {
        let t = text(
            "a b c",
            vec![r(0, 3, RangeKind::Bold), r(2, 3, RangeKind::Italic)],
        );
        let again = p(&back(&t));
        assert_eq!(again.body, "a b c", "{}", back(&t));
        assert!(again.ranges.contains(&r(0, 3, RangeKind::Bold)));
        assert!(again.ranges.contains(&r(2, 1, RangeKind::Italic)));
        assert!(again.ranges.contains(&r(4, 1, RangeKind::Italic)));
        let t = text(
            "ab cd ef",
            vec![r(0, 5, RangeKind::Bold), r(3, 5, RangeKind::Italic)],
        );
        let again = p(&back(&t));
        assert_eq!(again.body, "ab cd ef", "{}", back(&t));
        assert!(again.ranges.contains(&r(0, 5, RangeKind::Bold)));
    }

    // roundtrip-strict-escapes-inside-indented-code, semantics-indented-code-backslash-roundtrip,
    // interop-indented-code-roundtrip-adds-backslashes
    #[test]
    fn code_blocks_are_written_without_escapes() {
        let t = text("see `a`:\n\n    x_y = 1", vec![]);
        let md = back(&t);
        assert_eq!(md, "see \\`a\\`:\n\n    x_y = 1");
        assert_eq!(p(&md), t);
        let t = p("intro\n\n    re = \\d+\\.\\d+");
        assert_eq!(p(&back(&t)), t);
        assert_eq!(back(&t), "intro\n\n    re = \\d+\\.\\d+");
        let t = text("    x_y\n\nsee *this*", vec![]);
        let md = back(&t);
        assert_eq!(md, "    x_y\n\nsee \\*this\\*");
        assert_eq!(p(&md), t);
        // A fenced block, and a range that lies inside one is dropped.
        let t = text("```\nx_y *a*\n```\nok _a_", vec![]);
        assert_eq!(p(&back(&t)), t);
        let t = text("```\nbold\n```", vec![r(4, 4, RangeKind::Bold)]);
        assert_eq!(back(&t), "```\nbold\n```");
        let t = text("```\nm\n```", vec![r(4, 1, RangeKind::Mono)]);
        assert_eq!(back(&t), "```\nm\n```");
    }

    // roundtrip-bang-before-link-becomes-image, semantics-link-after-bang-becomes-image
    #[test]
    fn a_bang_before_a_link_is_escaped() {
        for (body, at) in [("Hi!docs", 3), ("Done!docs", 5)] {
            let t = text(body, vec![r(at, 4, RangeKind::Link("https://x.y/".into()))]);
            let md = back(&t);
            assert!(md.contains("\\!["), "{md}");
            assert_eq!(p(&md), t, "{md}");
        }
    }

    // roundtrip-inside-word-range-leaves-literal-markers
    #[test]
    fn a_range_the_reader_would_refuse_leaves_no_markers() {
        let t = text("abcdef", vec![r(2, 2, RangeKind::Bold)]);
        assert_eq!(back(&t), "abcdef");
        let t = text("我喜欢中文", vec![r(9, 6, RangeKind::Bold)]);
        assert_eq!(back(&t), "我喜欢中文");
        let t = text("ab cd", vec![r(1, 3, RangeKind::Italic)]);
        assert_eq!(back(&t), "ab cd");
        let t = text("ab|cd|", vec![r(2, 4, RangeKind::Spoiler)]);
        assert!(!back(&t).contains("||"), "{}", back(&t));
        // The range around a whole word is written.
        let t = text("ab cd", vec![r(3, 2, RangeKind::Italic)]);
        assert_eq!(back(&t), "ab *cd*");
    }

    // W7 (the chat's Allow)
    #[test]
    fn the_prefill_follows_what_the_chat_carries() {
        let no_links = Allow {
            link: false,
            ..Allow::ALL
        };
        let t = text("[link](https://x.y)", vec![]);
        assert_eq!(to_markdown(&t, &names(), no_links), "[link](https://x.y)");
        // (The destination is the reader's own, so only the `[` that would open the link is
        // escaped; it reads back as plain text.)
        let md = to_markdown(&t, &names(), Allow::ALL);
        assert_eq!(md, "\\[link](https://x.y)");
        assert_eq!(parse(&md, Allow::ALL).unwrap(), t);
        let plain = text("plain words, no marks", vec![]);
        assert_eq!(
            to_markdown(&plain, &names(), Allow::NONE),
            "plain words, no marks"
        );
        // A kind the chat does not carry is left out, and nothing is written for it.
        let t = text(
            "a b",
            vec![r(0, 1, RangeKind::Bold), r(2, 1, RangeKind::Italic)],
        );
        let only_italic = Allow {
            bold: false,
            ..Allow::ALL
        };
        assert_eq!(to_markdown(&t, &names(), only_italic), "a *b*");
        assert_eq!(to_markdown(&t, &names(), Allow::NONE), "a b");
        // With the chat's own rules the strict mode escapes only what acts there.
        let t = text("a*b* [x] _y_", vec![]);
        assert_eq!(to_markdown(&t, &names(), Allow::NONE), "a*b* [x] _y_");
    }

    // ---- round 3 (the second adversarial check)

    fn within_10s<T>(f: impl FnOnce() -> T) -> T {
        let start = std::time::Instant::now();
        let out = f();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        out
    }

    // parse-spoiler-around-inline-link
    #[test]
    fn a_spoiler_around_a_link_makes_both() {
        let t = p("||[secret](https://x.y)||");
        assert_eq!(t.body, "secret");
        assert!(
            t.ranges.contains(&r(0, 6, RangeKind::Spoiler)),
            "{:?}",
            t.ranges
        );
        assert!(
            t.ranges
                .contains(&r(0, 6, RangeKind::Link("https://x.y".into())))
        );
    }

    // parse-bold-around-link-before-quote
    #[test]
    fn bold_around_a_link_inside_quotes_makes_both() {
        let t = p("\"**[a](https://x.y)**\"");
        assert_eq!(t.body, "\"a\"");
        assert!(
            t.ranges.contains(&r(1, 1, RangeKind::Bold)),
            "{:?}",
            t.ranges
        );
        assert!(
            t.ranges
                .contains(&r(1, 1, RangeKind::Link("https://x.y".into())))
        );
    }

    // parse-escape-after-link-kept
    #[test]
    fn an_escape_after_a_link_loses_its_backslash() {
        let t = p("[a](https://x.y)\\* b");
        assert_eq!(t.body, "a* b");
        assert_eq!(
            t.ranges,
            vec![r(0, 1, RangeKind::Link("https://x.y".into()))]
        );
    }

    // write-link-dest-taken-as-bare-url-swallows-following-markers
    #[test]
    fn a_link_destination_is_no_bare_address_for_the_writer() {
        let t = text(
            "ab cd",
            vec![
                r(0, 4, RangeKind::Link("https://u".into())),
                r(3, 2, RangeKind::Bold),
            ],
        );
        let md = back(&t);
        let again = p(&md);
        assert_eq!(again.body, "ab cd", "{md}");
        assert!(
            again
                .ranges
                .contains(&r(0, 4, RangeKind::Link("https://u".into()))),
            "{md}"
        );
        assert!(
            again.ranges.iter().any(|x| x.kind == RangeKind::Bold),
            "{md}"
        );
    }

    // parse-bare-url-after-quote-marker
    #[test]
    fn a_bare_address_after_a_quote_marker_keeps_its_markers() {
        let s = ">https://x.y/__init__.py";
        assert_eq!(p(s), text(s, vec![]));
    }

    // parse-bare-url-in-quotes-or-spoiler
    #[test]
    fn a_bare_address_in_quotes_or_a_spoiler() {
        let s = "see \"https://x.y/__init__.py\"";
        assert_eq!(p(s), text(s, vec![]));
        let t = p("||https://x.y/a_b_c||");
        assert_eq!(t.body, "https://x.y/a_b_c");
        assert_eq!(t.ranges, vec![r(0, 17, RangeKind::Spoiler)]);
        let s = "[https://x.y/__a__";
        assert_eq!(p(s), text(s, vec![]));
    }

    #[test]
    fn a_bare_address_ends_as_cmark_gfm_ends_it() {
        fn end(s: &str) -> &str {
            &s[..trim_url_end(s, None)]
        }
        assert_eq!(end("https://x.y/a?!.,:*_~'\"|"), "https://x.y/a");
        assert_eq!(end("https://x.y/a&amp;"), "https://x.y/a");
        assert_eq!(end("https://x.y/a;"), "https://x.y/a");
        assert_eq!(end("https://x.y/a_(b))"), "https://x.y/a_(b)");
        assert_eq!(end("https://x.y/(a)"), "https://x.y/(a)");
    }

    // parse-trim-url-end-paren-run-quadratic
    #[test]
    fn a_run_of_closing_parentheses_is_trimmed_in_time() {
        let t = within_10s(|| p(&format!("https://x.y{}", ")".repeat(100_000))));
        assert_eq!(t.body.len(), 11 + 100_000);
    }

    // robust-bare-url-trailing-parens-quadratic
    #[test]
    fn many_closing_parentheses_after_an_address_are_read_in_time() {
        let t = within_10s(|| p(&format!("see https://a.b/{}", ")".repeat(50_000))));
        assert!(t.ranges.is_empty());
    }

    // parse-nested-emphasis-word-edge-quadratic
    #[test]
    fn a_hundred_thousand_stars_are_read_in_time() {
        let t = within_10s(|| p(&format!("{}a{}", "*".repeat(100_000), "*".repeat(100_000))));
        assert!(t.body.contains('a'));
    }

    // robust-word-edge-look-past-markers-quadratic
    #[test]
    fn fifty_thousand_stars_are_read_in_time() {
        let t = within_10s(|| p(&format!("{}a{}", "*".repeat(50_000), "*".repeat(50_000))));
        assert!(t.body.contains('a'));
    }

    // parse-real-dest-loses-blockquote-context
    #[test]
    fn a_link_destination_on_a_quoted_continuation_line() {
        let t = p("> [a](\n> https://x.y)");
        assert!(
            t.ranges
                .iter()
                .any(|x| x.kind == RangeKind::Link("https://x.y".into())),
            "{t:?}"
        );
    }

    // write-strict-escape-inside-bare-url
    #[test]
    fn the_writer_leaves_a_bare_address_unescaped() {
        let t = text("https://x.y/a_b *c*", vec![]);
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        assert!(md.starts_with("https://x.y/a_b "), "{md}");
    }

    // write-strict-escape-inside-refused-autolink-link-off
    #[test]
    fn the_writer_leaves_a_refused_autolink_unescaped() {
        let off = Allow {
            link: false,
            ..Allow::ALL
        };
        let t = text("see <https://a.b/x_y> *c*", vec![]);
        let md = to_markdown(&t, &names(), off);
        assert_eq!(parse(&md, off).unwrap(), t, "{md}");
        assert!(md.contains("<https://a.b/x_y>"), "{md}");
    }

    // write-strict-escape-inside-code-span-mono-off
    #[test]
    fn the_writer_leaves_a_code_span_unescaped_when_monospace_is_off() {
        let t = text("see `a\\.b`", vec![]);
        let md = to_markdown(&t, &names(), Allow::NONE);
        assert_eq!(parse(&md, Allow::NONE).unwrap(), t, "{md}");
        assert_eq!(md, "see `a\\.b`");
    }

    // write-strict-escape-turns-star-list-into-indented-code
    #[test]
    fn the_writer_keeps_the_structure_of_a_list() {
        let t = text("* a\n\n    x_y\n\nz *w*", vec![]);
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        assert!(md.starts_with("* a"), "{md}");
        let t = text("***\n\ntext _a_", vec![]);
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        let t = text("1. one\n2. two *x*", vec![]);
        assert_eq!(p(&back(&t)), t);
    }

    // write-spoiler-close-swallowed-by-bare-url
    #[test]
    fn a_spoiler_over_an_address_is_written_and_read_back() {
        let t = text("see https://x.y", vec![r(0, 15, RangeKind::Spoiler)]);
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        // An edge inside the address cannot be said.
        let t = text("see https://x.y", vec![r(0, 9, RangeKind::Bold)]);
        let md = back(&t);
        assert!(
            p(&md).ranges.is_empty() && p(&md).body == "see https://x.y",
            "{md}"
        );
    }

    // write-bold-close-swallowed-by-bare-url
    #[test]
    fn a_bold_over_an_address_is_written_and_read_back() {
        let t = text("see https://x.y; then", vec![r(0, 15, RangeKind::Bold)]);
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
    }

    // robust-writer-writes-non-web-link-markers
    #[test]
    fn a_link_that_is_no_web_address_is_not_written() {
        for url in ["mailto:a@b.c", "https://x.y/a b", "tg://user?id=1"] {
            let t = text("mail me", vec![r(0, 7, RangeKind::Link(url.into()))]);
            assert_eq!(back(&t), "mail me", "{url}");
        }
    }

    // write-tilde-before-italic-with-strike-off
    #[test]
    fn a_tilde_before_an_italic_is_looked_past_when_strike_is_off() {
        let a = Allow {
            strike: false,
            ..Allow::ALL
        };
        let t = text("x~a", vec![r(2, 1, RangeKind::Italic)]);
        let md = to_markdown(&t, &names(), a);
        assert_eq!(md, "x~a");
        assert_eq!(parse(&md, a).unwrap().body, "x~a");
        // With strike on the tilde is escaped, and the italic after a letter is still refused.
        let md = to_markdown(&t, &names(), Allow::ALL);
        assert_eq!(parse(&md, Allow::ALL).unwrap().body, "x~a");
    }

    // robust-reopen-whitespace-duplicated-by-mono
    #[test]
    fn a_code_span_at_a_reopen_does_not_repeat_the_white_space() {
        let t = text(
            "(a) b",
            vec![
                r(0, 3, RangeKind::Bold),
                r(1, 4, RangeKind::Italic),
                r(3, 2, RangeKind::Mono),
            ],
        );
        let md = back(&t);
        assert_eq!(p(&md).body, "(a) b", "{md}");
    }

    // write-timing-sweep-quadratic-in-pieces
    #[test]
    fn thirty_thousand_pieces_are_written_in_time() {
        let t = text(
            &"a ".repeat(30_000),
            (0..30_000u32)
                .map(|k| r(2 * k, 1, RangeKind::Bold))
                .collect(),
        );
        let md = within_10s(|| back(&t));
        assert!(md.starts_with("**a** **a**"));
    }

    // robust-to-markdown-sweep-quadratic-in-pieces
    #[test]
    fn twenty_thousand_pieces_are_written_in_time() {
        let t = Text {
            body: "a ".repeat(20_000).trim_end().to_owned(),
            ranges: (0..20_000u32)
                .map(|k| r(2 * k, 1, RangeKind::Bold))
                .collect(),
        };
        let md = within_10s(|| to_markdown(&t, &NameMap::default(), Allow::ALL));
        assert!(md.starts_with("**a** **a**"));
    }

    // write-mention-label-touching-a-letter-lost
    #[test]
    fn a_label_beside_a_letter_that_stood_there_stays_a_mention() {
        let u = UserId::from_parts("signal", "u1").unwrap();
        let original = text("谢谢\u{FFFC}", vec![r(6, 3, RangeKind::Mention(u.clone()))]);
        assert_eq!(back(&original), "谢谢@Ari");
        let out = with_mentions_of(p("谢谢@Ari!"), &original, &names());
        assert_eq!(out.body, "谢谢\u{FFFC}!");
        assert_eq!(out.ranges, vec![r(6, 3, RangeKind::Mention(u.clone()))]);
        // A NEW letter beside it still refuses the label.
        let out = with_mentions_of(p("谢谢@Arina"), &original, &names());
        assert!(out.ranges.is_empty(), "{out:?}");
        let out = with_mentions_of(p("x谢谢@Ari"), &original, &names());
        assert_eq!(out.ranges.len(), 1);
    }

    // robust-mentions-cubic-when-labels-are-cut
    #[test]
    fn two_thousand_cut_labels_are_judged_in_time() {
        let u = UserId::from_parts("signal", "u1").unwrap();
        let mut n = NameMap::default();
        n.insert(u.clone(), "Ari Bo".to_owned());
        let original = Text {
            body: "\u{FFFC} ".repeat(2000).trim_end().to_owned(),
            ranges: (0..2000u32)
                .map(|k| r(4 * k, 3, RangeKind::Mention(u.clone())))
                .collect(),
        };
        let typed = p(&"@Ari **Bo** ".repeat(2000));
        let out = within_10s(|| with_mentions_of(typed, &original, &n));
        assert!(out.body.len() > 1000);
    }

    // ---- Round 3 findings (X3), one test per id.

    #[test]
    fn parse_link_text_url_swallows_bold_closer() {
        assert_eq!(
            p("[**https://x.y**](https://x.y)"),
            text(
                "https://x.y",
                vec![
                    r(0, 11, RangeKind::Bold),
                    r(0, 11, RangeKind::Link("https://x.y".into()))
                ]
            )
        );
    }

    #[test]
    fn parse_link_text_url_swallows_spoiler_closer() {
        assert_eq!(
            p("[||https://x.y||](https://x.y)"),
            text(
                "https://x.y",
                vec![
                    r(0, 11, RangeKind::Spoiler),
                    r(0, 11, RangeKind::Link("https://x.y".into()))
                ]
            )
        );
    }

    #[test]
    fn parse_code_span_url_runs_past_closing_backtick() {
        assert_eq!(
            p("see `https://x.y`\u{2014}**now**."),
            text(
                "see https://x.y\u{2014}now.",
                vec![r(4, 11, RangeKind::Mono), r(18, 3, RangeKind::Bold)]
            )
        );
    }

    #[test]
    fn robust_parse_bare_url_from_code_span_masks_markers() {
        assert_eq!(
            p("`https://x.y`**bold**"),
            text(
                "https://x.ybold",
                vec![r(0, 11, RangeKind::Mono), r(11, 4, RangeKind::Bold)]
            )
        );
    }

    #[test]
    fn robust_parse_bare_url_in_link_text_masks_bold() {
        assert_eq!(
            p("[**https://x.y**](https://z.w)"),
            text(
                "https://x.y",
                vec![
                    r(0, 11, RangeKind::Bold),
                    r(0, 11, RangeKind::Link("https://z.w".into()))
                ]
            )
        );
        assert_eq!(
            p("[see https://x.y](https://z.w)*it*"),
            text(
                "see https://x.yit",
                vec![
                    r(0, 15, RangeKind::Link("https://z.w".into())),
                    r(15, 2, RangeKind::Italic)
                ]
            )
        );
    }

    #[test]
    fn write_edged_range_inside_link_over_bare_url() {
        let t = text(
            "see https://x.y",
            vec![
                r(0, 15, RangeKind::Link("https://u".into())),
                r(4, 11, RangeKind::Bold),
            ],
        );
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        assert_eq!(
            p("[**https://x.y**](https://u)"),
            text(
                "https://x.y",
                vec![
                    r(0, 11, RangeKind::Bold),
                    r(0, 11, RangeKind::Link("https://u".into()))
                ]
            )
        );
    }

    #[test]
    fn parse_real_dest_blockquote_continuation_with_underscore() {
        assert_eq!(
            p("> [a](\n> https://x.y/a_b)"),
            text(
                "> a",
                vec![r(2, 1, RangeKind::Link("https://x.y/a_b".into()))]
            )
        );
    }

    #[test]
    fn parse_spoiler_across_blank_line_of_a_quote() {
        let s = "> ||a\n>\n> b||";
        assert_eq!(p(s), text(s, vec![]));
        let s = "> ||a\n> >  \n> b||";
        assert_eq!(p(s), text(s, vec![]));
    }

    #[test]
    fn write_third_writing_escapes_protected_text() {
        let t = text("see `a` https://x.y/a_b", vec![]);
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        assert!(!md.contains("a\\_b"), "{md}");
    }

    /// Every text keeps its body through the writer, whatever its ranges (the last writing, every
    /// mark escaped and no range, always reads back).
    #[test]
    fn the_last_writing_keeps_every_body() {
        const BITS: &[&str] = &[
            "`",
            "```",
            "~~~",
            "*",
            "**",
            "_",
            "~",
            "|",
            "||",
            "\\",
            "[",
            "]",
            "(",
            ")",
            "<",
            ">",
            "!",
            "&amp;",
            "#",
            "-",
            "+",
            "1.",
            "=",
            ":",
            " ",
            "    ",
            "\t",
            "\n",
            "\n\n",
            "> ",
            "- ",
            "a",
            "b",
            "https://x.y",
            "<https://x.y>",
            "](https://x.y)",
            "\u{e9}",
            "\r\n",
            "\u{1}",
            "\u{FFFC}",
        ];
        let kinds = [
            RangeKind::Bold,
            RangeKind::Italic,
            RangeKind::Strike,
            RangeKind::Spoiler,
            RangeKind::Mono,
            RangeKind::Link("https://x.y".into()),
        ];
        let allows = [
            Allow::ALL,
            Allow::NONE,
            Allow {
                spoiler: true,
                ..Allow::NONE
            },
            Allow {
                mono: false,
                ..Allow::ALL
            },
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |m: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as usize) % m
        };
        for _ in 0..20_000 {
            let n = 1 + next(12);
            let body: String = (0..n).map(|_| BITS[next(BITS.len())]).collect();
            let edges: Vec<usize> = (0..=body.len())
                .filter(|&i| body.is_char_boundary(i))
                .collect();
            let mut ranges = Vec::new();
            for _ in 0..next(4) {
                let a = edges[next(edges.len())];
                let b = edges[next(edges.len())];
                if a < b {
                    ranges.push(r(
                        a as u32,
                        (b - a) as u32,
                        kinds[next(kinds.len())].clone(),
                    ));
                }
            }
            let t = text(&body, ranges);
            let allow = allows[next(allows.len())];
            let md = to_markdown(&t, &names(), allow);
            let want = clean(&body);
            let got = parse(&md, allow).map(|t| t.body).unwrap_or_default();
            assert_eq!(got, want, "{body:?} -> {md:?} ({allow:?})");
        }
    }

    #[test]
    fn write_strict_escape_after_bare_url_joins_url() {
        for s in ["*https://x.y*", "||https://x.y||", "_see https://x.y_"] {
            let t = text(s, vec![]);
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
    }

    #[test]
    fn write_bold_over_star_bullet_literal_markers() {
        for kind in [RangeKind::Bold, RangeKind::Italic] {
            let t = text("* a", vec![r(0, 3, kind)]);
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
        // A marker that only follows the bullet leaves it as it is.
        let t = text("* a", vec![r(2, 1, RangeKind::Bold)]);
        assert_eq!(back(&t), "* **a**");
    }

    fn u(id: &str) -> UserId {
        UserId::from_parts("signal", id).unwrap()
    }

    #[test]
    fn write_adjacent_mentions_second_lost() {
        let mut n = names();
        n.insert(u("u2"), "Bo".to_owned());
        let orig = text(
            "\u{FFFC}\u{FFFC}",
            vec![
                r(0, 3, RangeKind::Mention(u("u1"))),
                r(3, 3, RangeKind::Mention(u("u2"))),
            ],
        );
        assert_eq!(to_markdown(&orig, &n, Allow::ALL), "@Ari@Bo");
        assert_eq!(
            with_mentions_of(p("@Ari@Bo hi"), &orig, &n),
            text(
                "\u{FFFC}\u{FFFC} hi",
                vec![
                    r(0, 3, RangeKind::Mention(u("u1"))),
                    r(3, 3, RangeKind::Mention(u("u2")))
                ]
            )
        );
    }

    #[test]
    fn write_same_name_mention_goes_to_removed_person() {
        let mut n = names();
        n.insert(u("u2"), "Ari".to_owned());
        let orig = text(
            "\u{FFFC} and \u{FFFC}",
            vec![
                r(0, 3, RangeKind::Mention(u("u1"))),
                r(8, 3, RangeKind::Mention(u("u2"))),
            ],
        );
        assert_eq!(to_markdown(&orig, &n, Allow::ALL), "@Ari and @Ari");
        assert_eq!(
            with_mentions_of(p("and @Ari"), &orig, &n),
            text("and \u{FFFC}", vec![r(4, 3, RangeKind::Mention(u("u2")))])
        );
        // The first one kept, the second one deleted.
        assert_eq!(
            with_mentions_of(p("@Ari and"), &orig, &n),
            text("\u{FFFC} and", vec![r(0, 3, RangeKind::Mention(u("u1")))])
        );
    }

    #[test]
    fn robust_mentions_unfound_labels_quadratic() {
        let mut n = NameMap::default();
        n.insert(u("u1"), "Ari Bo".to_owned());
        let original = Text {
            body: "\u{FFFC} ".repeat(20_000).trim_end().to_owned(),
            ranges: (0..20_000u32)
                .map(|k| r(4 * k, 3, RangeKind::Mention(u("u1"))))
                .collect(),
        };
        let mentions = |t: &Text| {
            t.ranges
                .iter()
                .filter(|r| matches!(r.kind, RangeKind::Mention(_)))
                .count()
        };
        // Every label cut by a bold edge: in the common start, and (the first and last
        // characters changed) all in the middle.
        for typed in [
            "@Ari **Bo** ".repeat(20_000),
            format!("> {}!", "@Ari **Bo** ".repeat(20_000)),
        ] {
            let typed = parse(&typed, Allow::ALL).unwrap();
            let start = std::time::Instant::now();
            let out = with_mentions_of(typed, &original, &n);
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "{:?}",
                start.elapsed()
            );
            assert_eq!(mentions(&out), 0);
        }
        // All in the middle and all standing: each finds its own.
        let typed = parse(&format!("> {}!", "@Ari Bo ".repeat(20_000)), Allow::ALL).unwrap();
        let start = std::time::Instant::now();
        let out = with_mentions_of(typed, &original, &n);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(mentions(&out), 20_000);
    }

    #[test]
    fn write_spoiler_beside_unescaped_marker_dropped() {
        let allow = Allow {
            spoiler: true,
            ..Allow::NONE
        };
        let t = text("a*b", vec![r(2, 1, RangeKind::Spoiler)]);
        let md = to_markdown(&t, &names(), allow);
        assert_eq!(md, "a*||b||");
        assert_eq!(parse(&md, allow), Some(t));
    }

    #[test]
    fn write_link_destination_not_preserved() {
        for url in [
            "https://x.y/a\\_b",
            "https://x.y/?a=1&amp;b=2",
            "https://x.y/(a)<b",
            "https://x.y/a\\b&#x41;",
        ] {
            let t = text("go", vec![r(0, 2, RangeKind::Link(url.into()))]);
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
        // A plain `&` stays as it is.
        let t = text(
            "go",
            vec![r(0, 2, RangeKind::Link("https://x.y/?a=1&b=2".into()))],
        );
        assert_eq!(back(&t), "[go](https://x.y/?a=1&b=2)");
    }

    #[test]
    fn robust_write_past_look_quadratic_restricted_allow() {
        let cases = [
            (
                "~",
                RangeKind::Bold,
                Allow {
                    strike: false,
                    ..Allow::ALL
                },
            ),
            (
                "*",
                RangeKind::Spoiler,
                Allow {
                    spoiler: true,
                    ..Allow::NONE
                },
            ),
        ];
        for (mark, kind, allow) in cases {
            let t = Text {
                body: mark.repeat(100_000),
                ranges: (0..20_000u32).map(|k| r(5 * k, 1, kind.clone())).collect(),
            };
            let start = std::time::Instant::now();
            let md = to_markdown(&t, &NameMap::default(), allow);
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "{:?}",
                start.elapsed()
            );
            assert_eq!(parse(&md, allow).unwrap().body, t.body);
        }
    }

    #[test]
    fn robust_write_nested_links_literal_markers() {
        let link = |k: u32| RangeKind::Link(format!("https://x.y/{k}"));
        for ranges in [
            vec![r(0, 3, link(0)), r(1, 1, link(1))],
            vec![r(0, 2, link(0)), r(1, 2, link(1))],
        ] {
            let t = text("abc", ranges);
            let md = back(&t);
            let again = p(&md);
            assert_eq!(again.body, "abc", "{md}");
            assert_eq!(again.ranges.len(), 1, "{md}");
            assert!(matches!(again.ranges[0].kind, RangeKind::Link(_)), "{md}");
        }
    }

    #[test]
    fn robust_write_crossing_links_quadratic_output() {
        let n = 2000u32;
        let t = Text {
            body: "a".repeat(2 * n as usize),
            ranges: (0..n)
                .map(|i| r(i, n, RangeKind::Link(format!("https://x.y/{i}"))))
                .collect(),
        };
        let start = std::time::Instant::now();
        let md = back(&t);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert!(md.len() < 2 * t.body.len(), "{}", md.len());
        assert_eq!(p(&md).body, t.body);
    }

    #[test]
    fn receive_composer_escaped_fence_becomes_live_code_block() {
        for s in [
            "\\```py\nprint(1)\nthat is how it looks",
            "\\~~~\nx",
            "  \\```",
            "- \\```",
            "1. \\~~~~",
        ] {
            assert_eq!(p(s), text(s, vec![]), "{s}");
        }
        // Not at a line's start, or fewer than three: the backslash goes.
        assert_eq!(p("a \\```").body, "a ```");
        assert_eq!(p("\\``").body, "``");
        // Every mark escaped (the writer's strict form): the marks.
        assert_eq!(p("\\`\\`\\`py").body, "```py");
        // The writer gives such a body back.
        for s in ["\\```py\nx", "```a```", "```a```\n```b```\n```c```"] {
            let t = text(s, vec![]);
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
    }

    // ---- Round 4 findings (X3), one test per id.

    #[test]
    fn parse_fence_escape_tab_after_list_marker() {
        for s in ["-\t\\```", "1.\t\\```", "  -\t\\~~~"] {
            assert_eq!(p(s), text(s, vec![]), "{s:?}");
        }
    }

    #[test]
    fn robust_fence_escape_tab_after_list_marker() {
        for s in ["-\t\\```py", "1.\t\\```py", "  -\t\\~~~", " -\t\\```py"] {
            assert_eq!(p(s), text(s, vec![]), "{s:?}");
        }
    }

    #[test]
    fn parse_fence_escape_after_cut_opening_marker() {
        let cases = [
            ("**\\```**", RangeKind::Bold),
            ("*\\```*", RangeKind::Italic),
            ("~~\\```~~", RangeKind::Strike),
            (
                "[\\```](https://x.y)",
                RangeKind::Link("https://x.y".into()),
            ),
        ];
        // A run under a range is no fence on a receiver (`html.rs` `fence_open`): no backslash
        // stays (round 6, fence-tilde-kept-backslash-after-three-marks-still-fences).
        for (s, kind) in cases {
            assert_eq!(p(s), text("```", vec![r(0, 3, kind)]), "{s:?}");
        }
    }

    #[test]
    fn parse_fence_escape_kept_before_code_span_delims() {
        assert_eq!(p("\\```a``"), text("`a", vec![r(1, 1, RangeKind::Mono)]));
        assert_eq!(p("\\~~~a~~"), text("~a", vec![r(1, 1, RangeKind::Strike)]));
    }

    #[test]
    fn parse_fence_escape_after_line_separator() {
        for s in ["a\u{2028}\\```py\nx", "a\u{2029}\\~~~\nx"] {
            assert_eq!(p(s), text(s, vec![]), "{s:?}");
        }
    }

    #[test]
    fn parse_partly_escaped_run_becomes_fence() {
        for s in ["``\\`py\nx", "`\\``py\nx"] {
            assert_eq!(p(s), text(s, vec![]), "{s:?}");
        }
        // Every mark escaped stays the writer's strict form: the marks.
        assert_eq!(p("\\`\\`\\`py\nx").body, "```py\nx");
    }

    #[test]
    fn parse_real_dest_quoted_title_loses_link() {
        assert_eq!(
            p("> [a](https://x.y \"<\n> b\")"),
            text("> a", vec![r(2, 1, RangeKind::Link("https://x.y".into()))])
        );
        assert_eq!(
            p("> [a](\n> https://x.y/<b)"),
            text(
                "> a",
                vec![r(2, 1, RangeKind::Link("https://x.y/<b".into()))]
            )
        );
    }

    #[test]
    fn parse_spoiler_indented_gt_line_not_blank() {
        assert_eq!(
            p("||a\n    >\nb||"),
            text("a\n    >\nb", vec![r(0, 9, RangeKind::Spoiler)])
        );
        let t = p("> ||a\n>     >\n> b||");
        assert_eq!(
            t.ranges
                .iter()
                .filter(|r| r.kind == RangeKind::Spoiler)
                .count(),
            1,
            "{:?}",
            t.ranges
        );
        // A real chain of quote markers is still a blank line: no spoiler across it.
        assert!(p("||a\n> >\nb||").ranges.is_empty());
    }

    #[test]
    fn parse_trailing_backslash_parity() {
        let s = "https://x.y\\\\.";
        assert_eq!(p(s), text(s, vec![]));
        assert_eq!(
            p("**https://x.y\\\\**"),
            text("https://x.y\\\\", vec![r(0, 13, RangeKind::Bold)])
        );
        // One backslash at the address's end escapes what follows.
        assert_eq!(p("https://x.y\\.").body, "https://x.y.");
    }

    #[test]
    fn write_mono_after_reopen_loses_all_ranges() {
        for t in [
            text(
                "x y z",
                vec![
                    r(0, 3, RangeKind::Bold),
                    r(2, 3, RangeKind::Italic),
                    r(3, 2, RangeKind::Mono),
                ],
            ),
            text(
                "(a) b",
                vec![
                    r(0, 3, RangeKind::Bold),
                    r(1, 4, RangeKind::Italic),
                    r(3, 2, RangeKind::Mono),
                ],
            ),
        ] {
            let md = back(&t);
            // The code span cannot start on the reopen's white space: it alone is lost.
            let want = joined(text(&t.body, t.ranges[..2].to_vec()));
            assert_eq!(joined(p(&md)), want, "{md}");
        }
    }

    #[test]
    fn robust_mono_leading_space_at_reopen_drops_all_ranges() {
        let t = text(
            "a b c",
            vec![
                r(0, 3, RangeKind::Bold),
                r(2, 3, RangeKind::Italic),
                r(3, 2, RangeKind::Mono),
            ],
        );
        let md = back(&t);
        let want = joined(text("a b c", t.ranges[..2].to_vec()));
        assert_eq!(joined(p(&md)), want, "{md}");
    }

    #[test]
    fn write_variation_selector_before_punct_range() {
        let body = "\u{2764}\u{FE0F}(a) b";
        let t = text(
            body,
            vec![r(6, 3, RangeKind::Bold), r(10, 1, RangeKind::Italic)],
        );
        let md = back(&t);
        assert_eq!(
            p(&md),
            text(body, vec![r(10, 1, RangeKind::Italic)]),
            "{md}"
        );
        // After a symbol (punctuation to CommonMark) the bold is said.
        let t = text(
            "\u{2764}(a) b",
            vec![r(3, 3, RangeKind::Bold), r(7, 1, RangeKind::Italic)],
        );
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
    }

    #[test]
    fn write_crossing_at_punctuation_loses_all_ranges() {
        let t = text(
            "(a) b",
            vec![
                r(0, 2, RangeKind::Bold),
                r(1, 2, RangeKind::Italic),
                r(4, 1, RangeKind::Strike),
            ],
        );
        let md = back(&t);
        assert_eq!(
            p(&md),
            text(
                "(a) b",
                vec![r(0, 2, RangeKind::Bold), r(4, 1, RangeKind::Strike)]
            ),
            "{md}"
        );
        // A strike crossing a bold between two punctuation marks is said.
        let t = text(
            "a ((b)) c",
            vec![
                r(2, 4, RangeKind::Bold),
                r(3, 4, RangeKind::Strike),
                r(8, 1, RangeKind::Italic),
            ],
        );
        let md = back(&t);
        assert_eq!(joined(p(&md)), joined(t.clone()), "{md}");
    }

    // The safety net of the writer: a piece no local rule catches costs only itself.
    #[test]
    fn write_retry_keeps_the_ranges_that_read_back() {
        // `**` before `~~` after a variation selector cannot open.
        let body = "\u{FE0F}a b";
        let t = text(
            body,
            vec![
                r(3, 1, RangeKind::Bold),
                r(3, 1, RangeKind::Strike),
                r(5, 1, RangeKind::Italic),
            ],
        );
        let md = back(&t);
        assert_eq!(
            p(&md),
            text(
                body,
                vec![r(3, 1, RangeKind::Strike), r(5, 1, RangeKind::Italic)]
            ),
            "{md}"
        );
    }

    #[test]
    fn robust_mention_lost_beside_dropped_control_char() {
        let original = text("x\u{7}\u{FFFC}", vec![r(2, 3, RangeKind::Mention(u("u1")))]);
        assert_eq!(back(&original), "x@Ari");
        assert_eq!(
            with_mentions_of(p("x@Ari!"), &original, &names()),
            text("x\u{FFFC}!", vec![r(1, 3, RangeKind::Mention(u("u1")))])
        );
    }

    #[test]
    fn robust_multiline_link_long_url_output_blowup() {
        let body = "a\n".repeat(50_000).trim_end().to_owned();
        let len = body.len() as u32;
        let t = text(
            &body,
            vec![r(
                0,
                len,
                RangeKind::Link(format!("https://x.y/{}", "p".repeat(2000))),
            )],
        );
        let start = std::time::Instant::now();
        let md = back(&t);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert!(md.len() < 4 * body.len(), "{}", md.len());
        assert_eq!(p(&md).body, body);
        // A link over a few lines is still said on each.
        let t = text(
            "a\nb",
            vec![r(0, 3, RangeKind::Link("https://x.y/p".into()))],
        );
        let md = back(&t);
        assert_eq!(p(&md).ranges.len(), 2, "{md}");
    }

    // ---- Round 5 findings (X3), one test per id.

    #[test]
    fn parse_lt_mask_per_link_quadratic() {
        let src = format!("{}?^%", "[a](http://x) ".repeat(30_000));
        let start = std::time::Instant::now();
        let t = parse(&src, Allow::ALL).expect("a text");
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        assert_eq!(t.body, format!("{}?^%", "a ".repeat(30_000)));
        assert_eq!(t.ranges.len(), 30_000);
        assert!(
            t.ranges
                .iter()
                .all(|r| r.len == 1 && r.kind == RangeKind::Link("http://x".into()))
        );
        // A destination with a `<` in it is still read back when the source holds every mask.
        assert_eq!(
            p("? [a](https://x.y/<b) ^ % $"),
            text(
                "? a ^ % $",
                vec![r(2, 1, RangeKind::Link("https://x.y/<b".into()))]
            )
        );
    }

    #[test]
    fn write_retry_drops_code_line_pieces() {
        let body = "- x\n\n    y\n\n\u{FE0F}a";
        let t = text(
            body,
            vec![
                r(9, 1, RangeKind::Italic),
                r(15, 1, RangeKind::Bold),
                r(15, 1, RangeKind::Strike),
            ],
        );
        let md = back(&t);
        assert_eq!(
            joined(p(&md)),
            joined(text(
                body,
                vec![r(9, 1, RangeKind::Italic), r(15, 1, RangeKind::Strike)]
            )),
            "{md}"
        );
    }

    #[test]
    fn write_read_back_greedy_misalign_drops_good_piece() {
        let body = "\u{FE0F}a)*b";
        let t = text(
            body,
            vec![
                r(3, 2, RangeKind::Bold),
                r(3, 2, RangeKind::Strike),
                r(5, 2, RangeKind::Italic),
            ],
        );
        let md = back(&t);
        assert_eq!(
            joined(p(&md)),
            joined(text(
                body,
                vec![r(3, 2, RangeKind::Strike), r(5, 2, RangeKind::Italic)]
            )),
            "{md}"
        );
    }

    #[test]
    fn write_fence_backslash_mono_net_goes_rangeless() {
        let t = text(
            "```x`\nb",
            vec![r(2, 3, RangeKind::Mono), r(6, 1, RangeKind::Bold)],
        );
        let md = back(&t);
        assert_eq!(joined(p(&md)), joined(t.clone()), "{md}");
        // The reader: a backtick run with a backtick in the rest of its line is no fence, so no
        // backslash stays.
        assert_eq!(p("\\`\\``` `x` ``\n**b**"), t);
        assert_eq!(p("\\```a`").body, "```a`");
        assert_eq!(p("\\```a `b`").body, "```a b");
        // A run with a mark of a code span's content is no fence.
        assert_eq!(
            p("\\`\\``` ` ``"),
            text("```", vec![r(2, 1, RangeKind::Mono)])
        );
        // The one-line form is a fence: the backslash stays.
        assert_eq!(p("\\```a```").body, "\\```a```");
        assert_eq!(p("\\````a```` ").body, "\\````a````");
        // A tilde fence may hold backticks.
        assert_eq!(p("\\~~~a`b").body, "\\~~~a`b");
    }

    #[test]
    fn edit_write_retry_drops_pieces_on_bare_code_lines() {
        let body = "\u{FE0F}a b\n- c\n\n    d e";
        let t = text(
            body,
            vec![
                r(3, 1, RangeKind::Bold),
                r(3, 1, RangeKind::Strike),
                r(5, 1, RangeKind::Italic),
                r(16, 1, RangeKind::Bold),
            ],
        );
        let md = back(&t);
        assert_eq!(
            joined(p(&md)),
            joined(text(
                body,
                vec![
                    r(3, 1, RangeKind::Strike),
                    r(5, 1, RangeKind::Italic),
                    r(16, 1, RangeKind::Bold),
                ]
            )),
            "{md}"
        );
    }

    // The writer's search is bounded: a long text whose pieces mostly cannot be said.
    #[test]
    fn a_long_text_of_pieces_that_cannot_be_said_is_written_in_time() {
        // `\u{FE0F}***~~a~~***`: the bold and the italic cannot open after the selector.
        let unit = "\u{FE0F}a bbbbbbbbb ";
        let n = 20_000 / 3;
        let body = unit.repeat(n);
        let w = unit.len() as u32;
        let mut ranges = Vec::new();
        for k in 0..n as u32 {
            for kind in [RangeKind::Bold, RangeKind::Italic, RangeKind::Strike] {
                ranges.push(r(k * w + 3, 1, kind));
            }
        }
        let t = text(&body, ranges);
        let start = std::time::Instant::now();
        let (md, spent) = written(&t, &NameMap::default(), Allow::ALL);
        let took = start.elapsed();
        println!(
            "{} bytes, {} ranges: {took:?}, {spent} bytes read",
            body.len(),
            t.ranges.len()
        );
        assert!(spent < READ_BUDGET + 16 * body.len(), "{spent}");
        // The bound guards the search's read budget, not the machine's speed: about 5 s in a
        // debug build on an idle PC, 8 s under load; without the budget it runs for minutes.
        assert!(took < std::time::Duration::from_secs(30), "{took:?}");
        let again = parse(&md, Allow::ALL).expect("a text");
        assert_eq!(again.body, body.trim_end());
        assert!(again.ranges.iter().all(|r| r.kind == RangeKind::Strike));
    }

    // ---- Property tests: what the writer returns reads back, and never says more than it had.

    /// xorshift64, fixed seed: the same cases every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    const TRICKY: &[char] = &[
        'a',
        'b',
        'x',
        '1',
        ' ',
        '\n',
        '\t',
        '*',
        '_',
        '~',
        '`',
        '|',
        '[',
        ']',
        '(',
        ')',
        '<',
        '>',
        '\\',
        '#',
        '-',
        '+',
        '.',
        '!',
        '&',
        ';',
        ':',
        '=',
        '\u{FE0F}',
        '\u{E9}',
        '\u{1F600}',
        '\u{2028}',
        '\u{3002}',
        '\u{A0}',
    ];

    const URLS: &[&str] = &[
        "http://x.y",
        "https://x.y/a_b",
        "https://x.y/(a)",
        "https://x.y/a)b",
        "https://x.y/a(b",
        "https://x.y/a\\b",
        "https://x.y/?a=1&amp;b",
        "https://x.y/?a&b",
    ];

    fn tricky(rng: &mut Rng, most: usize) -> String {
        (0..rng.below(most + 1))
            .map(|_| TRICKY[rng.below(TRICKY.len())])
            .collect()
    }

    fn restricted() -> Allow {
        Allow {
            strike: false,
            mono: false,
            ..Allow::ALL
        }
    }

    /// Whether every range of `got` lies inside a range of the same kind (and address) of
    /// `joined(of)`.
    fn inside_of(got: &Text, of: &Text) -> bool {
        let of = joined(of.clone());
        got.ranges.iter().all(|g| {
            of.ranges.iter().any(|o| {
                o.kind == g.kind && o.start <= g.start && g.start + g.len <= o.start + o.len
            })
        })
    }

    /// How many of `want`'s ranges (by kind name) come back whole in `got`.
    fn keep_rate(want: &Text, got: &Text, rates: &mut BTreeMap<&'static str, (usize, usize)>) {
        let got = joined(got.clone());
        for w in &joined(want.clone()).ranges {
            let name = match w.kind {
                RangeKind::Bold => "bold",
                RangeKind::Italic => "italic",
                RangeKind::Strike => "strike",
                RangeKind::Spoiler => "spoiler",
                RangeKind::Mono => "mono",
                RangeKind::Link(_) => "link",
                _ => "mention",
            };
            let kept = got.ranges.iter().any(|g| g == w);
            let e = rates.entry(name).or_default();
            e.0 += usize::from(kept);
            e.1 += 1;
        }
    }

    #[test]
    fn writer_round_trip_property() {
        let start = std::time::Instant::now();
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let mut rates = BTreeMap::new();
        let (mut cases, mut blank) = (0, 0);
        for n in 0..WRITER_CASES {
            let body = tricky(&mut rng, 24);
            let edges: Vec<usize> = (0..=body.len())
                .filter(|&i| body.is_char_boundary(i))
                .collect();
            let mut ranges = Vec::new();
            for _ in 0..rng.below(5) {
                let (a, b) = (edges[rng.below(edges.len())], edges[rng.below(edges.len())]);
                let kind = match rng.below(6) {
                    0 => RangeKind::Bold,
                    1 => RangeKind::Italic,
                    2 => RangeKind::Strike,
                    3 => RangeKind::Spoiler,
                    4 => RangeKind::Mono,
                    _ => RangeKind::Link(URLS[rng.below(URLS.len())].to_owned()),
                };
                if a < b {
                    ranges.push(r(a as u32, (b - a) as u32, kind));
                }
            }
            // The composer sends no trailing white space and no blank text.
            let body = body.trim_end().to_owned();
            if body.trim().is_empty() {
                blank += 1;
                continue;
            }
            ranges.retain(|x| x.start as usize + (x.len as usize) <= body.len());
            let t = text(&body, ranges);
            let allow = if n % 2 == 0 { Allow::ALL } else { restricted() };
            let md = to_markdown(&t, &NameMap::default(), allow);
            let got = parse(&md, allow);
            let Some(got) = got else {
                panic!("{t:?} -> {md:?} ({allow:?}): nothing read back");
            };
            assert_eq!(got.body, t.body, "{t:?} -> {md:?} ({allow:?})");
            assert!(
                inside_of(&got, &t),
                "{t:?} -> {md:?} ({allow:?}) -> {:?}",
                got.ranges
            );
            let said = Text {
                ranges: t
                    .ranges
                    .iter()
                    .filter(|x| allowed(&x.kind, allow))
                    .cloned()
                    .collect(),
                ..t.clone()
            };
            keep_rate(&said, &got, &mut rates);
            cases += 1;
        }
        println!(
            "writer: {cases} cases ({blank} blank left out) in {:?}; kept {rates:?}",
            start.elapsed()
        );
    }

    #[test]
    fn reader_round_trip_property() {
        let start = std::time::Instant::now();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut rates = BTreeMap::new();
        let (mut cases, mut whole) = (0, 0);
        for n in 0..READER_CASES {
            let raw = tricky(&mut rng, 32);
            let allow = if n % 2 == 0 { Allow::ALL } else { restricted() };
            let Some(t) = parse(&raw, allow) else {
                continue;
            };
            let md = to_markdown(&t, &NameMap::default(), allow);
            let Some(got) = parse(&md, allow) else {
                panic!("{raw:?} -> {t:?} -> {md:?} ({allow:?}): nothing read back");
            };
            assert_eq!(got.body, t.body, "{raw:?} -> {md:?} ({allow:?})");
            assert!(
                inside_of(&got, &t),
                "{raw:?} -> {t:?} -> {md:?} ({allow:?}) -> {:?}",
                got.ranges
            );
            keep_rate(&t, &got, &mut rates);
            whole += usize::from(joined(got) == joined(t));
            cases += 1;
        }
        println!(
            "reader: {cases} texts of {READER_CASES} inputs in {:?}, {whole} whole; kept {rates:?}",
            start.elapsed()
        );
    }

    // Round 6.

    #[test]
    fn fence_trailing_blank_code_span_drops_fence_backslash() {
        // The code span of white space at the end goes with that white space, so it says nothing
        // about the fence: the backslash stays.
        assert_eq!(p("\\```x ` `"), text("\\```x", vec![]));
        assert_eq!(p("\\```x `\u{a0}`"), text("\\```x", vec![]));
        // A code span that stays still makes the line no fence.
        assert_eq!(p("\\```x `y`").body, "```x y");
    }

    #[test]
    fn fence_one_line_fence_with_spoiler_keeps_stray_backslash() {
        // A receiver shows a block with a spoiler on its lines as text: no backslash is needed.
        assert_eq!(
            p("\\```a ||b|| ```"),
            text("```a b ```", vec![r(5, 1, RangeKind::Spoiler)])
        );
        // A fence runs to the end of the text here, and holds the spoiler.
        assert_eq!(
            p("\\```py ||x||"),
            text("```py x", vec![r(6, 1, RangeKind::Spoiler)])
        );
        // Up to its closing line.
        assert_eq!(p("\\```py\na ||x||\n```").body, "```py\na x\n```");
        // A spoiler past the closing line (here text that ends in the closing run) leaves the
        // block code: the backslash stays.
        assert_eq!(p("\\```py\na```\n||x||").body, "\\```py\na```\nx");
    }

    #[test]
    fn fence_tilde_kept_backslash_after_three_marks_still_fences() {
        // A run under a range is no fence on a receiver: no backslash stays, and the range holds
        // the whole run.
        assert_eq!(
            p("*~~~\\~x*\nnext"),
            text("~~~~x\nnext", vec![r(0, 5, RangeKind::Italic)])
        );
        assert_eq!(
            p("[~~~\\~x](https://e.example)"),
            text(
                "~~~~x",
                vec![r(0, 5, RangeKind::Link("https://e.example".into()))]
            )
        );
    }

    #[test]
    fn mono_mono_fence_content_line_start() {
        let t = p("`~~~` opens a block\n\nSee **docs**");
        assert_eq!(
            t,
            text(
                "~~~ opens a block\n\nSee docs",
                vec![r(0, 3, RangeKind::Mono), r(23, 4, RangeKind::Bold)]
            )
        );
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
    }

    #[test]
    fn mono_literal_backtick_run_then_inline_code() {
        let t = p("``` then `rust` here");
        assert_eq!(
            t,
            text("``` then rust here", vec![r(9, 4, RangeKind::Mono)])
        );
        // A run with a range over a mark is no fence either.
        for t in [
            t,
            text("```", vec![r(2, 1, RangeKind::Mono)]),
            text("```rust", vec![r(0, 7, RangeKind::Bold)]),
            text("a\n```rust\nb", vec![r(2, 7, RangeKind::Italic)]),
        ] {
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
        // A fence a receiver opens stays a block: its ranges are lost, as before.
        let t = text("```\nx\n```", vec![r(4, 1, RangeKind::Bold)]);
        assert_eq!(p(&back(&t)), text("```\nx\n```", vec![]));
    }

    #[test]
    fn mono_indented_code_span_at_line_start() {
        let t = p("`    x = 1`");
        assert_eq!(t, text("    x = 1", vec![r(0, 9, RangeKind::Mono)]));
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
        // A code span that starts in the indent.
        let t = p("  `  x`");
        assert_eq!(t, text("    x", vec![r(2, 3, RangeKind::Mono)]));
        let md = back(&t);
        assert_eq!(p(&md), t, "{md}");
    }

    #[test]
    fn mono_whitespace_only_code_span() {
        let t = p("split on ` ` here");
        assert_eq!(t, text("split on   here", vec![r(9, 1, RangeKind::Mono)]));
        for t in [t, text("a    b", vec![r(2, 2, RangeKind::Mono)])] {
            let md = back(&t);
            assert_eq!(p(&md), t, "{md}");
        }
        assert_eq!(code_span(" "), "` `");
        assert_eq!(code_span(" a "), "`  a  `");
    }

    #[test]
    fn a_cascade_of_fences_under_ranges_is_written_in_time() {
        // Each line would open a fence that hides the next; with a range over each run none is
        // a block for a receiver, and the walks again stop at their budget.
        let line = "~~~ x\n";
        let n = 2_000;
        let body = line.repeat(n);
        let body = body.trim_end();
        let ranges = (0..n)
            .map(|k| r((k * line.len()) as u32, 3, RangeKind::Mono))
            .collect();
        let t = text(body, ranges);
        let md = within_10s(|| back(&t));
        assert_eq!(p(&md).body, body);
    }

    // Found by `html.rs` `composer_and_receiver_agree_on_code_blocks`.
    #[test]
    fn parity_escaped_list_marker_before_fence() {
        // Without its backslash the line is a list item that opens a fence on a receiver.
        for s in ["\\-  ~~~x", "1\\. ```py", "\\* ~~~"] {
            assert_eq!(p(s).body, s, "{s:?}");
        }
        // Not when the line opens nothing anyway.
        assert_eq!(p("\\- x").body, "- x");
        assert_eq!(p("\\- ~~x").body, "- ~~x");
    }

    // Round 7.

    // search-escaped-marker-kept-with-fully-escaped-run
    #[test]
    fn search_escaped_marker_kept_with_fully_escaped_run() {
        // The writer's form that escapes everything: the marker loses its backslash as the run
        // does.
        assert_eq!(p("\\- \\~\\~\\~").body, "- ~~~");
        assert_eq!(p("1\\. \\`\\`\\`py").body, "1. ```py");
        // A run with a mark left unescaped still keeps the marker's.
        assert_eq!(p("\\- ~~~").body, "\\- ~~~");
        assert_eq!(p("1\\. ```py").body, "1\\. ```py");
    }

    // search-final-fallback-adds-backslash
    #[test]
    fn search_final_fallback_adds_backslash() {
        let t = text("    a\\*b\n\n- ~~~", vec![r(0, 8, RangeKind::Bold)]);
        assert_eq!(p(&back(&t)), text(&t.body, vec![]));
        let t = text("    a\\*b\n\n1. ```", vec![r(0, 8, RangeKind::Italic)]);
        assert_eq!(p(&back(&t)), text(&t.body, vec![]));
    }

    // writer-all-writing-keeps-list-marker-backslash
    #[test]
    fn writer_all_writing_keeps_list_marker_backslash() {
        for body in ["`\\*`\n- ~~~", "`\\*`\n* ```x", "`\\*`\n2) ~~~ a"] {
            let t = text(body, vec![]);
            assert_eq!(p(&back(&t)), t, "{body:?}");
        }
    }

    // search-indent-range-undrawn-loses-list-italic
    #[test]
    fn search_indent_range_undrawn_loses_list_italic() {
        let body = "    x = 1\n\n- step\n\n    see docs";
        let t = text(
            body,
            vec![r(0, 9, RangeKind::Bold), r(27, 4, RangeKind::Italic)],
        );
        assert_eq!(p(&back(&t)), text(body, vec![r(27, 4, RangeKind::Italic)]));
        // A code span that starts in the indent takes the block away: both are said.
        let t = text(
            body,
            vec![r(0, 9, RangeKind::Mono), r(27, 4, RangeKind::Italic)],
        );
        assert_eq!(p(&back(&t)), t);
    }

    // writer-inert-backtick-remnant-pairs-as-code-span
    #[test]
    fn writer_inert_backtick_remnant_pairs_as_code_span() {
        let t = p("`` ``` ``\n\\*a\\* ``\n\n- x\n\n    *y*");
        assert_eq!(
            t,
            text(
                "```\n*a* ``\n\n- x\n\n    y",
                vec![r(0, 3, RangeKind::Mono), r(21, 1, RangeKind::Italic)]
            )
        );
        assert_eq!(p(&back(&t)), t);
        // A longer run under a range, a remnant of two that a later pair would close.
        let t = text(
            "````\n*a* ``\n\n- x\n\n    y",
            vec![r(0, 4, RangeKind::Strike), r(22, 1, RangeKind::Italic)],
        );
        assert_eq!(p(&back(&t)), t);
    }

    // writer-empty-set-writing-reuses-inert-quiet
    #[test]
    fn writer_empty_set_writing_reuses_inert_quiet() {
        let t = p("- ~~~\n\\*b\\*\n`` ``` ``\n\\*a\\* ``");
        assert_eq!(
            t,
            text("- ~~~\n*b*\n```\n*a* ``", vec![r(10, 3, RangeKind::Mono)])
        );
        assert_eq!(p(&back(&t)), t);
        // A text whose every range is lost is written as its bare body: the spoiler beside a
        // letter cannot be said, and the block stays a block as typed.
        let body = "```\nax\n```";
        let t = text(body, vec![r(5, 1, RangeKind::Spoiler)]);
        assert_eq!(back(&t), back(&text(body, vec![])));
        assert_eq!(back(&t), body);
    }

    // writer-spoiler-on-fence-opener-line-lost
    #[test]
    fn writer_spoiler_on_fence_opener_line_lost() {
        let t = p("\\```py ||x||");
        assert_eq!(t, text("```py x", vec![r(6, 1, RangeKind::Spoiler)]));
        assert_eq!(p(&back(&t)), t);
        // On a later line of the block, on its closing run and on a one-line block.
        for t in [
            text("```py\nx\ny", vec![r(8, 1, RangeKind::Spoiler)]),
            text("~~~\nx\n~~~\nz", vec![r(6, 3, RangeKind::Spoiler)]),
            text("```\nx\n```\nz", vec![r(4, 1, RangeKind::Spoiler)]),
            text("```a b```", vec![r(5, 1, RangeKind::Spoiler)]),
        ] {
            assert_eq!(p(&back(&t)), t, "{:?}", t.body);
        }
    }

    // fence-refused-link-href-closing-run
    #[test]
    fn fence_refused_link_href_closing_run() {
        // `richtext` draws no link to an address with a user name or an empty host label, so the
        // reader makes none and the link stays as typed.
        for raw in ["[a](https://u@e.example/)", "[a](https://e..example/)"] {
            assert_eq!(p(raw), text(raw, vec![]), "{raw:?}");
        }
        let t = p("\\```py\nx [```](https://a@b.example/)\n||s||");
        assert!(
            !t.ranges
                .iter()
                .any(|r| matches!(r.kind, RangeKind::Link(_)))
        );
    }

    // fence-spoiled-href-link-closing-run
    #[test]
    fn fence_spoiled_href_link_closing_run() {
        // The spoiler takes the address from every link to it: line 1 closes the block, which is
        // then code, so the backslash stays.
        let t = p("\\```py\nx [```](https://e.example/)\n||[s](https://e.example/)||");
        assert_eq!(t.body, "\\```py\nx ```\ns");
        // An address the text holds by itself under a spoiler spoils it too.
        let t = p("\\```py\nx [```](https://e.example/)\n||https://e.example/||");
        assert_eq!(t.body, "\\```py\nx ```\nhttps://e.example/");
    }

    // receive-composer-counts-link-receiver-drops
    #[test]
    fn receive_composer_counts_link_receiver_drops() {
        let t = p("\\```\na\n[```](https://e.example/)\n||[x](https://e.example/)||");
        assert_eq!(t.body, "\\```\na\n```\nx");
        // Another address is not spoiled: the link styles the run, the block runs on to the
        // spoiler and is text, so no backslash is needed.
        let t = p("\\```\na\n[```](https://f.example/)\n||[x](https://e.example/)||");
        assert_eq!(t.body, "```\na\n```\nx");
    }

    // fence-autolink-closing-run-escape-lost
    #[test]
    fn fence_autolink_closing_run_escape_lost() {
        // A receiver's address ends before trailing backticks, so line 1 closes the block for it
        // as for the composer's mirror; line 2 opens one that holds the escaped line (the named
        // `text_then_closing_run` difference), and no backslash would stop it.
        let t = p("```\na https://e.example/```\n```\n\\```py\nx");
        assert_eq!(
            t,
            text("```\na https://e.example/```\n```\n```py\nx", vec![])
        );
    }

    // fence-autolink-closing-run-stray-backslash
    #[test]
    fn fence_autolink_closing_run_stray_backslash() {
        // Line 1 closes the block before the spoiler: it is code, so the backslash is needed.
        let t = p("\\```py\nx https://e.example/```\n||s||");
        assert_eq!(t.body, "\\```py\nx https://e.example/```\ns");
    }

    // fence-closing-fence-trailing-tab-or-nbsp
    #[test]
    fn fence_closing_fence_trailing_tab_or_nbsp() {
        // Only spaces may follow a closing run, as pulldown-cmark and a receiver read it: line 3
        // closes, and the escaped line keeps its backslash.
        for tail in ["\t", "\u{a0}"] {
            let raw = format!("```\na\n```{tail}\n```\n\\```py\nx");
            assert_eq!(p(&raw), text(&raw, vec![]), "{tail:?}");
        }
        // An escaped run with a tab or a no-break space after it closes nothing, so the block
        // runs on to the spoiler and is text: no backslash is needed.
        for tail in ["\t", "\u{a0}"] {
            let t = p(&format!("\\```\nx\n\\`\\`\\`{tail}\n||s||"));
            assert_eq!(t.body, format!("```\nx\n```{tail}\ns"), "{tail:?}");
        }
        // Spaces after the run close it (a `\r` before the end too): the block is code, the
        // backslash stays.
        for tail in ["  ", " \r"] {
            let t = p(&format!("\\```\nx\n\\`\\`\\`{tail}\n||s||"));
            assert!(t.body.starts_with("\\```\nx\n``` "), "{tail:?}");
        }
    }

    fn unit_text(units: usize, unit: &str, at: u32, kinds: &[RangeKind]) -> Text {
        let body = unit.repeat(units);
        let w = unit.len() as u32;
        let mut ranges = Vec::new();
        for k in 0..units as u32 {
            for kind in kinds {
                ranges.push(r(k * w + at, 1, kind.clone()));
            }
        }
        text(body.trim_end(), ranges)
    }

    // search-four-kb-300-unsayable-over-2s
    #[test]
    fn search_four_kb_300_unsayable_over_2s() {
        let unit = format!("\u{FE0F}a {} ", "b".repeat(21));
        let kinds = [RangeKind::Bold, RangeKind::Italic, RangeKind::Strike];
        let t = unit_text(150, &unit, 3, &kinds);
        let start = std::time::Instant::now();
        let (md, spent) = written(&t, &NameMap::default(), Allow::ALL);
        let took = start.elapsed();
        println!(
            "{} bytes, {} ranges: {took:?}, {spent} bytes read",
            t.body.len(),
            t.ranges.len()
        );
        // The checks stay within the budget of a 4 KB body (about 2 MiB and one writing more),
        // not the 16 MiB of a long one: it took 4.9 s in a debug build before.
        assert!(spent < 3 * 1024 * 1024, "{spent}");
        // The bound guards against a search without its budget (minutes), not the machine's
        // speed: about 0.5 s in a debug build on an idle PC.
        assert!(took < std::time::Duration::from_secs(20), "{took:?}");
        let again = p(&md);
        assert_eq!(again.body, t.body);
        assert!(again.ranges.iter().all(|r| r.kind == RangeKind::Strike));
    }

    #[test]
    fn a_message_of_4_kb_keeps_every_piece_it_can_say() {
        // 40 lines, 10 with a bold that cannot open after the selector, 30 with an italic word.
        let mut body = String::new();
        let mut ranges = Vec::new();
        let mut want = Vec::new();
        for k in 0..40u32 {
            let at = body.len() as u32;
            body.push_str(&format!(
                "\u{FE0F}a see item{k:02} of the list, with a few more words to make the line long \
                 enough to count.\n"
            ));
            match k % 4 {
                // `\u{FE0F}**~~a~~**`: one of the two cannot open after the selector.
                0 => ranges.extend([
                    r(at + 3, 1, RangeKind::Bold),
                    r(at + 3, 1, RangeKind::Strike),
                ]),
                3 => {}
                _ => {
                    let i = r(at + 9, 6, RangeKind::Italic);
                    ranges.push(i.clone());
                    want.push(i);
                }
            }
        }
        let t = text(body.trim_end(), ranges);
        let start = std::time::Instant::now();
        let got = p(&back(&t));
        println!(
            "{} bytes, {} ranges: {:?}, {} read back",
            t.body.len(),
            t.ranges.len(),
            start.elapsed(),
            got.ranges.len()
        );
        assert_eq!(got.body, t.body);
        assert!(want.iter().all(|i| got.ranges.contains(i)));
        // Of each bold and strike on one letter, one.
        assert_eq!(got.ranges.len(), want.len() + 10);
    }

    #[test]
    fn all_writing_of_no_piece_reads_back_property() {
        // Every body of both property tests' generators, written with no piece and every mark
        // escaped, reads back as itself (`to_markdown`'s last writing).
        let start = std::time::Instant::now();
        let mut cases = 0;
        let mut check = |body: &str, allow: Allow| {
            let shown = prefill_form(&text(body, vec![]), &NameMap::default()).0;
            let md = render(
                &sweep(&shown.body, &[], &bare_code_lines(&shown.body)).0,
                Mode::All,
            );
            let got = parse(&md, allow).map(|t| t.body);
            let want = shown.body.trim_end();
            if !want.trim().is_empty() {
                assert_eq!(got.as_deref(), Some(want), "{body:?} -> {md:?} ({allow:?})");
                cases += 1;
            }
        };
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for n in 0..READER_CASES {
            let raw = tricky(&mut rng, 32);
            let allow = if n % 2 == 0 { Allow::ALL } else { restricted() };
            if let Some(t) = parse(&raw, allow) {
                check(&t.body, allow);
            }
        }
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for n in 0..WRITER_CASES {
            let body = tricky(&mut rng, 24);
            check(&body, if n % 2 == 0 { Allow::ALL } else { restricted() });
        }
        println!("all writing: {cases} bodies in {:?}", start.elapsed());
    }

    // Round 8.

    // mirror-zones-masked-dest-refused-link-text-protected
    #[test]
    fn mirror_zones_masked_dest_refused_link_text_protected() {
        // The parsed copy has the `<` masked; the address `richtext` judges is the real one, so
        // the link is made and its text holds no bare address: the escape loses its backslash.
        let link = |u: &str| RangeKind::Link(u.into());
        assert_eq!(
            p("[https://e.example/a\\_b](https://<t>.e.example/)"),
            text(
                "https://e.example/a_b",
                vec![r(0, 21, link("https://<t>.e.example/"))]
            )
        );
        // The `%` mask (the source holds `?` and `^`), and `?` that is not unique (it holds `$`
        // and `%` too: the destination is read again from the source).
        assert_eq!(
            p("[https://e.example/a\\_b](https://<t>.e.example/?^)"),
            text(
                "https://e.example/a_b",
                vec![r(0, 21, link("https://<t>.e.example/?^"))]
            )
        );
        assert_eq!(
            p("[https://e.example/a\\_b](https://<t>.e.example/?^%$)"),
            text(
                "https://e.example/a_b",
                vec![r(0, 21, link("https://<t>.e.example/?^%$"))]
            )
        );
        // An address `richtext` refuses is no link: its text is text, and its bare address keeps
        // the backslash as before.
        assert_eq!(
            p("[https://e.example/a\\_b](https://<t>@e.example/)").ranges,
            vec![]
        );
    }

    // writer-writer-spoiler-after-receiver-text-form-close-dropped
    #[test]
    fn writer_writer_spoiler_after_receiver_text_form_close_dropped() {
        // CommonMark's fence runs to the end of the text; a receiver's closes on `npm i````, and
        // the line after it is text with its spoiler. The writer keeps the spoiler.
        let body = "```\nnpm i```\npassword: hunter2";
        let t = text(body, vec![r(23, 7, RangeKind::Spoiler)]);
        assert_eq!(p("\\`\\`\\`\nnpm i```\npassword: ||hunter2||"), t);
        assert_eq!(p(&back(&t)), t);
        // Any range on those lines, not only a spoiler.
        for kind in [
            RangeKind::Bold,
            RangeKind::Italic,
            RangeKind::Strike,
            RangeKind::Mono,
            RangeKind::Link("https://e.example/".into()),
        ] {
            let t = text(body, vec![r(23, 7, kind)]);
            assert_eq!(p(&back(&t)), t);
        }
        // In a list item.
        let t = text("- ```\n  a```\n  b c", vec![r(15, 1, RangeKind::Bold)]);
        assert_eq!(p(&back(&t)), t);
        // A range on the receiver's own block lines stays lost: a receiver draws them as code.
        let t = text(body, vec![r(4, 3, RangeKind::Bold)]);
        assert_eq!(p(&back(&t)), text(body, vec![]));
    }

    // writer-writer-quote-marker-italic-over-indented-block-lost
    #[test]
    fn writer_writer_quote_marker_italic_over_indented_block_lost() {
        // A range that starts at the quote's `>` and reaches into the indent: its marker,
        // written before the `>`, takes the quote and the indented block away.
        for kind in [RangeKind::Italic, RangeKind::Bold, RangeKind::Strike] {
            let t = text(">\t\tx", vec![r(0, 4, kind)]);
            assert_eq!(p(&back(&t)), t);
        }
        assert_eq!(
            p("*>\t\tx*"),
            text(">\t\tx", vec![r(0, 4, RangeKind::Italic)])
        );
        // A list item's marker (the known limit of round 7).
        let t = text("-     x", vec![r(0, 7, RangeKind::Bold)]);
        assert_eq!(p(&back(&t)), t);
        let t = text("a\n\n1.     x", vec![r(3, 8, RangeKind::Italic)]);
        assert_eq!(p(&back(&t)), t);
        // With a range the last writing cannot say (`\- a` there makes the `y` line indented
        // code), the block must be none for the other writings too.
        let t = text(
            "- a\n\n    y\n\n>\t\tx",
            vec![r(9, 1, RangeKind::Italic), r(12, 4, RangeKind::Italic)],
        );
        assert_eq!(p(&back(&t)), t);
        // A range inside the block alone: the last writing escapes the `>`, so the line is
        // text. Not on a line that is then indented code still.
        let t = text(">\t\tx", vec![r(3, 1, RangeKind::Italic)]);
        assert_eq!(p(&back(&t)), t);
        let t = text("a\n\n\t\tx", vec![r(5, 1, RangeKind::Italic)]);
        assert_eq!(p(&back(&t)), text("a\n\n\t\tx", vec![]));
    }

    // The writer property's italic lost in round 7 (case 19221): an indented block that only a
    // heading in a quote before it holds; the last writing escapes the heading, so the line is
    // text and the italic is said.
    #[test]
    fn writer_indented_block_held_by_a_quote_heading_keeps_its_italic() {
        let body = "- _;!#\n\u{1F600}\u{3002}~b\n>#\n\t~) |1";
        let t = text(body, vec![r(20, 4, RangeKind::Italic)]);
        let got = parse(
            &to_markdown(&t, &NameMap::default(), restricted()),
            restricted(),
        );
        assert_eq!(got, Some(text(body, vec![r(21, 2, RangeKind::Italic)])));
        let t = text(">#\n\tx *y*", vec![r(4, 1, RangeKind::Italic)]);
        assert_eq!(p(&back(&t)), t);
    }

    // Round 8b.

    // fix4-indented-piece-forces-last-writing-drops-spoiler
    #[test]
    fn fix4_indented_piece_forces_last_writing_drops_spoiler() {
        // Only the last writing says the italic in the quote's indented block, and it escapes
        // the list marker, so the item's continuation line becomes indented code. The spoiler
        // there comes first: the italic is lost, the spoiler stays.
        let body = ">\t\tx\n\n- a\n\n    y";
        let t = text(
            body,
            vec![r(3, 1, RangeKind::Italic), r(15, 1, RangeKind::Spoiler)],
        );
        assert_eq!(p(&back(&t)), text(body, vec![r(15, 1, RangeKind::Spoiler)]));
        // Not only a spoiler: what another writing says is never pushed out by such a piece.
        let body = ">\t\tx\n\n- a\n\n    y z w";
        let said = vec![
            r(15, 1, RangeKind::Bold),
            r(17, 1, RangeKind::Italic),
            r(19, 1, RangeKind::Strike),
        ];
        let mut all = said.clone();
        all.push(r(3, 1, RangeKind::Italic));
        assert_eq!(p(&back(&text(body, all))), text(body, said));
        // The same with the indented piece last in the body.
        let body = "- a\n\n    y z w\n\n>\t\tx";
        let said = vec![
            r(9, 1, RangeKind::Bold),
            r(11, 1, RangeKind::Italic),
            r(13, 1, RangeKind::Strike),
        ];
        let mut all = said.clone();
        all.push(r(18, 1, RangeKind::Italic));
        assert_eq!(p(&back(&text(body, all))), text(body, said));
        // Two spoilers that cannot be said together: the one another writing says stays.
        let body = ">\t\tx\n\n- a\n\n    y";
        let t = text(
            body,
            vec![r(3, 1, RangeKind::Spoiler), r(15, 1, RangeKind::Spoiler)],
        );
        assert_eq!(p(&back(&t)), text(body, vec![r(15, 1, RangeKind::Spoiler)]));
        // A spoiler only the last writing says still comes before a bold.
        let t = text(
            body,
            vec![r(3, 1, RangeKind::Spoiler), r(15, 1, RangeKind::Bold)],
        );
        assert_eq!(p(&back(&t)), text(body, vec![r(3, 1, RangeKind::Spoiler)]));
        // Alone, the indented piece is still said (round 8's fix 4).
        let t = text(body, vec![r(3, 1, RangeKind::Italic)]);
        assert_eq!(p(&back(&t)), t);
    }

    /// `units` repeats of `>\t\tx\n\n- a\n\n    y\n\n`, the end trimmed, with an italic on each
    /// `x` (only the last writing says it) and a bold on each `y` (a line the last writing makes
    /// indented code).
    fn quote_and_list_units(units: u32) -> Text {
        let unit = ">\t\tx\n\n- a\n\n    y\n\n";
        let w = unit.len() as u32;
        let mut ranges = Vec::new();
        for k in 0..units {
            ranges.push(r(k * w + 3, 1, RangeKind::Italic));
            ranges.push(r(k * w + 15, 1, RangeKind::Bold));
        }
        text(unit.repeat(units as usize).trim_end(), ranges)
    }

    // fix4-indented-pieces-search-cost
    #[test]
    fn fix4_indented_pieces_search_cost() {
        for units in [150, 2500] {
            let t = quote_and_list_units(units);
            let start = std::time::Instant::now();
            let (md, spent) = written(&t, &NameMap::default(), Allow::ALL);
            let took = start.elapsed();
            let got = p(&md);
            println!(
                "{} bytes, {} ranges: {took:?}, {spent} bytes read, {} kept",
                t.body.len(),
                t.ranges.len(),
                got.ranges.len()
            );
            assert_eq!(got.body, t.body);
            // Every bold, no italic: one writing for the bolds, none for each italic.
            let bolds: Vec<TextRange> = t
                .ranges
                .iter()
                .filter(|x| x.kind == RangeKind::Bold)
                .cloned()
                .collect();
            assert_eq!(got.ranges, bolds);
            // A few writings, not a budget's worth (12.5 MiB for 45 KB).
            assert!(spent < 20 * t.body.len(), "{spent}");
            // About 0.1 s for 45 KB in a debug build on an idle PC (4.6 s before); the bound
            // guards against a search by attempts, not the machine's speed.
            assert!(took < std::time::Duration::from_secs(10), "{took:?}");
        }
    }

    // writer-receiver-close-line-is-walk-opener-range-lost
    #[test]
    fn writer_receiver_close_line_is_walk_opener_range_lost() {
        // CommonMark ends the list item and its fence, then opens a fence at the col-0 run; a
        // receiver closes its own block on that line, so the next line is text with its bold.
        let t = text("- ```\n  a\n```\nb BB", vec![r(16, 2, RangeKind::Bold)]);
        let md = back(&t);
        assert_eq!(md, "- ```\n  a\n\\`\\`\\`\nb **BB**");
        assert_eq!(p(&md), t);
        for t in [
            // The walk's opener is the line after a receiver's Text-form close (its block's
            // closing line).
            text(
                "```\na```\n```\nb\n```\nc BB",
                vec![r(21, 2, RangeKind::Bold)],
            ),
            text("- ~~~\n  a\n~~~\nb BB", vec![r(16, 2, RangeKind::Bold)]),
            text(
                "- ```\n  a\n```\nb BB\nc",
                vec![r(16, 2, RangeKind::Italic)],
            ),
            text(
                "- ```\n  a\n```\nb BB",
                vec![r(16, 2, RangeKind::Link("https://e.example/".into()))],
            ),
        ] {
            assert_eq!(p(&back(&t)), t, "{:?}", t.body);
        }
        // The walk's opener inside a block the receiver opened earlier and still holds: its
        // lines are code on receipt either way; the range is said and reads back.
        let t = text(
            "- ```\n  a\n~~~\nb BB\n```",
            vec![r(16, 2, RangeKind::Bold)],
        );
        assert_eq!(p(&back(&t)), t);
        // A spoiler there was never lost (the block holds a spoiler: text on receipt).
        let t = text(
            "```\na```\n```\nb\n```\nc SS",
            vec![r(21, 2, RangeKind::Spoiler)],
        );
        assert_eq!(p(&back(&t)), t);
        // A walk block the receiver opens and holds whole stays a block: a range in it is lost.
        let t = text("```\nb BB\n```\nc", vec![r(6, 2, RangeKind::Bold)]);
        assert_eq!(p(&back(&t)), text(t.body.as_str(), vec![]));
    }

    const WRITER_CASES: usize = 20_000;
    const READER_CASES: usize = 20_000;
}
