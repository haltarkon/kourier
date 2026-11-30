//! The view model's whitelisted message HTML (`RichText::html`: `<b> <i> <s> <code> <br/>`,
//! `<a href>`, escaped text, `&nbsp;`) back into styled runs for the wire, and fenced code
//! blocks (```` ``` ````) out of the text.
//!
//! The HTML is our own (`kourier_viewmodel::richtext`), so anything else in it is a bug there:
//! an unknown tag is dropped, an unknown entity is kept as text. The text the runs spell is
//! `RichText::plain` (a `&nbsp;` is a space, `<br/>` a line break), so the spoiler ranges, in
//! UTF-16 units of `plain`, mark the runs they cover.

use kourier_viewmodel::RichText;
use kourier_viewmodel::richtext::MENTION_HREF;
use kourier_wire::dto::{Block, Span};

#[derive(Clone, Default, PartialEq)]
struct Style {
    b: u32,
    i: u32,
    s: u32,
    code: u32,
    link: Option<String>,
    mention: bool,
    spoiler: bool,
}

/// The runs of `rt`, merged where the style does not change.
pub fn spans(rt: &RichText) -> Vec<Span> {
    let mut out = Runs::new(rt);
    let mut style = Style::default();
    let mut links: Vec<(Option<String>, bool)> = Vec::new();
    // The ellipsis "Read more" appends to the markup is not text: a client draws its own.
    let html = rt.html.as_str();
    let html = match rt.more {
        true => html.strip_suffix('…').unwrap_or(html),
        false => html,
    };
    let mut pos16: u32 = 0;
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        match c {
            '<' => {
                let Some(end) = rest.find('>') else {
                    // Not ours: keep it as text.
                    out.push_str(rest, &style, &mut pos16);
                    break;
                };
                let tag = &rest[1..end];
                rest = &rest[end + 1..];
                match tag {
                    "b" => style.b += 1,
                    "/b" => style.b = style.b.saturating_sub(1),
                    "i" => style.i += 1,
                    "/i" => style.i = style.i.saturating_sub(1),
                    "s" => style.s += 1,
                    "/s" => style.s = style.s.saturating_sub(1),
                    "code" => style.code += 1,
                    "/code" => style.code = style.code.saturating_sub(1),
                    "br/" | "br" | "br /" => out.push_str("\n", &style, &mut pos16),
                    "/a" => {
                        let (link, mention) = links.pop().unwrap_or((None, false));
                        style.link = link;
                        style.mention = mention;
                    }
                    t if t.starts_with("a href=\"") => {
                        links.push((style.link.take(), style.mention));
                        let href = t["a href=\"".len()..].trim_end_matches('"');
                        let href = unescape(href);
                        if href.starts_with(MENTION_HREF) {
                            style.mention = true;
                        } else {
                            style.link = Some(href);
                        }
                    }
                    _ => {}
                }
            }
            '&' => {
                let (text, used) = entity(rest);
                out.push_str(&text, &style, &mut pos16);
                rest = &rest[used..];
            }
            _ => {
                let next = rest.find(['<', '&']).unwrap_or(rest.len());
                out.push_str(&rest[..next], &style, &mut pos16);
                rest = &rest[next..];
            }
        }
    }
    out.spans
}

struct Runs {
    spans: Vec<Span>,
    /// The spoiler ranges (UTF-16 units), sorted and merged, and the first one not yet passed.
    hidden: Vec<(u32, u32)>,
    next: usize,
}

impl Runs {
    fn new(rt: &RichText) -> Runs {
        let mut ranges: Vec<(u32, u32)> = rt
            .spoilers
            .iter()
            .filter(|s| s.len > 0)
            .map(|s| (s.start, s.start.saturating_add(s.len)))
            .collect();
        ranges.sort_unstable();
        let mut hidden: Vec<(u32, u32)> = Vec::new();
        for (a, b) in ranges {
            match hidden.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => hidden.push((a, b)),
            }
        }
        Runs {
            spans: Vec::new(),
            hidden,
            next: 0,
        }
    }

    /// Appends `text` char by char: a spoiler border may fall inside it. The position only
    /// grows, so one moving index over the sorted spoilers answers each char in O(1).
    fn push_str(&mut self, text: &str, style: &Style, pos16: &mut u32) {
        for c in text.chars() {
            while self.hidden.get(self.next).is_some_and(|r| r.1 <= *pos16) {
                self.next += 1;
            }
            let spoiler = self.hidden.get(self.next).is_some_and(|r| r.0 <= *pos16);
            *pos16 += c.len_utf16() as u32;
            // A link under a spoiler does not open while it is hidden; it is no link here.
            let link = if spoiler { None } else { style.link.as_ref() };
            match self.spans.last_mut() {
                Some(last)
                    if last.b == (style.b > 0)
                        && last.i == (style.i > 0)
                        && last.s == (style.s > 0)
                        && last.code == (style.code > 0)
                        && last.link.as_ref() == link
                        && last.mention == style.mention
                        && last.spoiler == spoiler =>
                {
                    last.text.push(c)
                }
                _ => self.spans.push(Span {
                    text: c.to_string(),
                    b: style.b > 0,
                    i: style.i > 0,
                    s: style.s > 0,
                    code: style.code > 0,
                    link: link.cloned(),
                    mention: style.mention,
                    spoiler,
                }),
            }
        }
    }
}

fn same_style(a: &Span, b: &Span) -> bool {
    a.b == b.b
        && a.i == b.i
        && a.s == b.s
        && a.code == b.code
        && a.link == b.link
        && a.mention == b.mention
        && a.spoiler == b.spoiler
}

/// The entity at the start of `s` (which starts with `&`): its text and the bytes it used.
fn entity(s: &str) -> (String, usize) {
    // The first 12 BYTES, searched as bytes: a slice of the str could end inside a character.
    let Some(end) = s.as_bytes().iter().take(12).position(|&b| b == b';') else {
        return ("&".into(), 1);
    };
    let name = &s[1..end];
    let text = match name {
        "amp" => "&".to_owned(),
        "lt" => "<".to_owned(),
        "gt" => ">".to_owned(),
        "quot" => "\"".to_owned(),
        "apos" => "'".to_owned(),
        "nbsp" => " ".to_owned(),
        n if n.starts_with("#x") || n.starts_with("#X") => {
            match u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32)
            {
                Some(c) => c.to_string(),
                None => return ("&".into(), 1),
            }
        }
        n if n.starts_with('#') => match n[1..].parse::<u32>().ok().and_then(char::from_u32) {
            Some(c) => c.to_string(),
            None => return ("&".into(), 1),
        },
        _ => return ("&".into(), 1),
    };
    (text, end + 1)
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let (text, used) = entity(&rest[at..]);
        out.push_str(&text);
        rest = &rest[at + used..];
    }
    out.push_str(rest);
    out
}

/// A fenced code block that is open: what closes it and what it holds so far.
struct OpenFence {
    lang: String,
    body: Vec<String>,
    /// The fence's character (backtick or tilde) and how many of it opened the block.
    ch: char,
    len: usize,
    /// The spaces the block's lines lose: the opening line's indent (up to three), or, after a
    /// list item's marker, the width of the marker and its spaces.
    indent: usize,
    /// The column of the list item's text (0 outside a list item): a closing fence may stand up
    /// to three spaces further in than this.
    container: usize,
    /// The list item's marker the block stands in (a line of text of its own), if any.
    lead: Option<String>,
    /// The lines the block spans so far (the opening line, the body, the closing line), as
    /// they arrived: a block with a spoiler in it is not a block (see `finish_fence`).
    raw: Vec<Vec<Span>>,
}

enum Opening {
    /// ```` ```code``` ```` on one line.
    OneLine(String),
    Fence(OpenFence),
}

/// How a line closes the open block.
enum Closing {
    /// A line of the fence's run alone.
    Line,
    /// Text ending in the run (WhatsApp's form): the text is the line up to this byte.
    Text(usize),
}

/// Whether a monospace run covers a byte at or after `from` of the line's text.
fn mono_from(line: &[Span], from: usize) -> bool {
    let mut at = 0;
    for s in line {
        at += s.text.len();
        if at > from && s.code {
            return true;
        }
    }
    false
}

/// UTF-16 units of `t[..to]`, where the line starts at `start16`.
fn units_to(t: &str, to: usize, start16: u32) -> u32 {
    start16 + t[..to].encode_utf16().count() as u32
}

/// Whether a run carries any style: bold, italic, strike, code, a link, a mention or a spoiler.
/// A fence's mark that carries one is text a person styled, never a fence.
fn styled(s: &Span) -> bool {
    s.b || s.i || s.s || s.code || s.link.is_some() || s.mention || s.spoiler
}

/// Whether a styled run ([`styled`]) covers any byte of `from..to` of the line's text (one walk).
fn styled_within(line: &[Span], from: usize, to: usize) -> bool {
    let mut start = 0;
    for s in line {
        let end = start + s.text.len();
        if start >= to {
            break;
        }
        if styled(s) && end > from {
            return true;
        }
        start = end;
    }
    false
}

fn leading_spaces(t: &str) -> usize {
    t.bytes().take_while(|b| *b == b' ').count()
}

/// A fence's run at byte `at`: `n >= 3` backticks or tildes; the character, its length and the
/// rest of the line.
fn run_at(t: &str, at: usize) -> Option<(char, usize, &str)> {
    let s = t.get(at..)?;
    let ch = s.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = s.chars().take_while(|c| *c == ch).count();
    (n >= 3).then(|| (ch, n, &s[n..]))
}

/// A list item's marker at the start of `t` (up to three spaces, then `-`, `*`, `+` or one to
/// nine digits and `.` or `)`, then one to four spaces and more text): where the marker ends and
/// where the item's text starts.
fn list_marker(t: &str) -> Option<(usize, usize)> {
    let sp = leading_spaces(t);
    if sp > 3 {
        return None;
    }
    let rest = &t[sp..];
    let width = match rest.chars().next()? {
        '-' | '*' | '+' => 1,
        c if c.is_ascii_digit() => {
            let n = rest.bytes().take_while(u8::is_ascii_digit).count();
            if n > 9 || !matches!(rest.as_bytes().get(n), Some(b'.' | b')')) {
                return None;
            }
            n + 1
        }
        _ => return None,
    };
    let end = sp + width;
    let spaces = leading_spaces(&t[end..]);
    ((1..=4).contains(&spaces) && end + spaces < t.len()).then_some((end, end + spaces))
}

/// The language an info string of one word names, cut at the first comma ("rust,ignore" is
/// rust); `None` when it is no language name.
fn fence_lang(info: &str) -> Option<String> {
    let word = info.split(',').next().unwrap_or("");
    word.chars()
        .all(|c| c.is_alphanumeric() || "+-_#.".contains(c))
        .then(|| word.to_owned())
}

/// Whether `t` holds a run of exactly `len` backticks.
fn has_run_of(t: &str, len: usize) -> bool {
    t.split(|c| c != '`').any(|r| r.len() == len)
}

/// A line that opens a fenced block (CommonMark's fences: three or more backticks or tildes, up
/// to three spaces in, or after a list item's marker); a run with a mark that carries a style
/// ([`styled`]) is no fence, and a backtick fence whose info string holds a backtick or code is
/// no fence unless the line also ends in the closing run (a one-line block). The list item's
/// marker, when there is one, stays a line of text (the first of the result).
fn fence_open(
    t: &str,
    line: &[Span],
    start: u32,
    tabs: &[u32],
) -> Option<(Option<String>, Opening)> {
    let sp = leading_spaces(t);
    let (at, lead, indent, container) = if sp <= 3 && run_at(t, sp).is_some() {
        (sp, None, sp, 0)
    } else {
        let (end, col) = list_marker(t)?;
        run_at(t, col)?;
        (col, Some(t[..end].to_owned()), col, col)
    };
    let (ch, len, rest) = run_at(t, at)?;
    // A run any of whose marks carries a style (bold, italic, strike, code, a link, a mention,
    // a spoiler) is text a person styled, no fence (the composer keeps no escape before such a
    // run, `markdown_in::fence_run`).
    if styled_within(line, at, at + len) {
        return None;
    }
    let after = at + len;
    let from16 = units_to(t, after, start);
    if ch == '`' {
        let tail = rest.trim_end();
        let run = tail.chars().rev().take_while(|c| *c == '`').count();
        if run >= len && run < tail.chars().count() {
            let inner = &tail[..tail.len() - run];
            // The first run of the opener's length closes a code span: when one stands before
            // the trailing run, the line is prose with spans, not one block.
            if !has_run_of(inner, len) {
                let inner = with_tabs(inner, from16, tabs);
                let inner = inner
                    .strip_prefix(' ')
                    .unwrap_or(&inner)
                    .trim_end()
                    .to_owned();
                return Some((lead, Opening::OneLine(inner)));
            }
        }
        // A monospace run in the rest is a code span the sender wrote: its backticks are not
        // in the text any more, but it makes the line a paragraph, as in CommonMark.
        if rest.contains('`') || mono_from(line, after) {
            return None;
        }
    }
    // A one-word info string is the language; any other text after the run is the first line
    // of the block (WhatsApp's form: nothing typed is lost).
    let info = rest.trim();
    let (lang, body) = match fence_lang(info) {
        _ if info.is_empty() => (String::new(), Vec::new()),
        Some(l) if !info.contains(char::is_whitespace) => (l, Vec::new()),
        _ => {
            // The first line of the code keeps its white space (a tab, an indent) but the one
            // space that parts it from the run.
            let first = with_tabs(rest.trim_end(), from16, tabs);
            let first = first.strip_prefix(' ').unwrap_or(&first).to_owned();
            (String::new(), vec![first])
        }
    };
    Some((
        lead.clone(),
        Opening::Fence(OpenFence {
            lang,
            body,
            ch,
            len,
            indent,
            container,
            lead: lead.clone(),
            raw: Vec::new(),
        }),
    ))
}

/// Whether `t` closes the open block: a line of at least as many of the same character with
/// only spaces (U+0020) after it, up to the end of the line, where one `\r` counts as the end
/// (`Some(None)`; a tab, written as four spaces and recorded in `tabs`, is no space here, as in
/// pulldown-cmark), or text ending in such a run of backticks
/// (`Some(Text(end))`: the text is the line up to byte `end`). Not when the run's first mark
/// carries a style ([`styled`]). `markdown_in::fence_closes` mirrors this.
fn fence_close(
    t: &str,
    line: &[Span],
    open: &OpenFence,
    start: u32,
    tabs: &[u32],
) -> Option<Closing> {
    let sp = leading_spaces(t);
    if sp <= open.container + 3
        && let Some((ch, len, rest)) = run_at(t, sp)
        && ch == open.ch
        && len >= open.len
        && only_spaces_to_end(rest)
        && !tab_in(
            tabs,
            units_to(t, t.len() - rest.len(), start),
            units_to(t, t.len(), start),
        )
        && !styled_within(line, sp, sp + 1)
    {
        return Some(Closing::Line);
    }
    if open.ch == '`' {
        let tr = t.trim_end();
        let run = tr.chars().rev().take_while(|c| *c == '`').count();
        let at = tr.len() - run;
        if run >= open.len
            && at > 0
            && !t.trim_start().starts_with('`')
            && !styled_within(line, at, at + 1)
        {
            return Some(Closing::Text(at));
        }
    }
    None
}

/// Whether `rest` is spaces (U+0020 only) and then the end of the line (one `\r` may stand before it).
fn only_spaces_to_end(rest: &str) -> bool {
    rest.strip_suffix('\r')
        .unwrap_or(rest)
        .bytes()
        .all(|b| b == b' ')
}

/// Whether a tab the message held starts at a UTF-16 offset of `from..to`.
fn tab_in(tabs: &[u32], from: u32, to: u32) -> bool {
    let i = tabs.partition_point(|p| *p < from);
    tabs.get(i).is_some_and(|p| *p < to)
}

/// `text` (a line that starts at UTF-16 offset `start16` of the message's plain text) with each
/// tab the message held put back where `richtext` wrote it as four spaces.
fn with_tabs(text: &str, start16: u32, tabs: &[u32]) -> String {
    if tabs.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut pos = start16;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ' ' && tabs.binary_search(&pos).is_ok() {
            // The first of four.
            let mut more = 0;
            while more < 3 && chars.peek() == Some(&' ') {
                chars.next();
                more += 1;
            }
            if more == 3 {
                out.push('\t');
                pos += 4;
                continue;
            }
            out.push(' ');
            out.push_str(&" ".repeat(more));
            pos += 1 + more as u32;
            continue;
        }
        out.push(c);
        pos += c.len_utf16() as u32;
    }
    out
}

/// The tags a run of monospace lines may start with to name its language (WhatsApp and Telegram
/// carry ```` ```rust ```` as a first line of monospace "rust"). Only common ones: a first line
/// of one other word ("hello", "SELECT") stays code.
const MONO_LANGS: &[&str] = &[
    "bash",
    "c",
    "c++",
    "cpp",
    "cs",
    "csharp",
    "css",
    "diff",
    "dockerfile",
    "go",
    "html",
    "ini",
    "java",
    "javascript",
    "js",
    "json",
    "jsx",
    "kotlin",
    "kt",
    "lua",
    "make",
    "makefile",
    "markdown",
    "md",
    "php",
    "py",
    "python",
    "rb",
    "ruby",
    "rs",
    "rust",
    "scss",
    "sh",
    "shell",
    "sql",
    "swift",
    "toml",
    "ts",
    "tsx",
    "typescript",
    "xml",
    "yaml",
    "yml",
    "zsh",
];

/// A line of the message, or a run of whole lines that monospace covers.
enum Item {
    Line(Vec<Span>, u32),
    /// Lines of a code run (as they arrived, and where they start).
    /// The lines, and whether the line break before the first is code-styled (the range began
    /// before it, so no info string can stand there).
    Mono(Vec<(Vec<Span>, u32)>, bool),
}

/// The blocks of a message text: text runs, with every fenced code block (CommonMark's fence: a
/// line of three or more backticks or tildes, closed by a line of at least as many of the same
/// character, or the end; the info string's first word, cut at a comma, is the language) as a
/// block of its own. A run of monospace that covers whole lines (more than one) is a code block
/// too: WhatsApp and Telegram carry a block that way, without its fences; its first line is the
/// language when it is a known tag alone ([`MONO_LANGS`]) and the range began at it (a code-styled break before it means it is code). The one-line form ```code``` holds no other run of the opener's length, and loses one leading space and its trailing white space. A blank line joins two
/// lines of one run only when the line breaks around it are monospace too (one range spans it).
/// Monospace lines inside an open fence are its code. A run of marks any of which carries a
/// style (bold, italic, strike, code, a link, a mention, a spoiler) opens no block, and a closing
/// run whose first mark carries one closes none: a person styled those marks as text. A fence or
/// a run that holds a spoiler stays text with its spans: a code block has no way to hide its
/// text.
pub fn text_blocks(rt: &RichText) -> Vec<Block> {
    let runs = spans(rt);
    // Lines of runs, each with where it starts (UTF-16 units of the plain text).
    let mut lines: Vec<(Vec<Span>, u32)> = vec![(Vec::new(), 0)];
    // Whether the line break before each line is code-styled (inside a monospace range).
    let mut brk: Vec<bool> = vec![false];
    let mut pos16: u32 = 0;
    for span in runs {
        let mut parts = span.text.split('\n').peekable();
        while let Some(part) = parts.next() {
            if !part.is_empty() {
                let mut piece = span.clone();
                piece.text = part.to_owned();
                pos16 += part.encode_utf16().count() as u32;
                lines.last_mut().expect("a line").0.push(piece);
            }
            if parts.peek().is_some() {
                pos16 += 1;
                lines.push((Vec::new(), pos16));
                brk.push(span.code);
            }
        }
    }
    let line_text = |l: &[Span]| l.iter().map(|s| s.text.as_str()).collect::<String>();
    // Whole lines of monospace, two or more together. Blank lines between them stay in only
    // when every line break around them is monospace too (one range spans them): two ranges
    // with a blank line between are two runs. A run that holds a spoiler is text (below).
    let full_mono = |l: &[Span]| !l.is_empty() && l.iter().all(|s| s.code);
    let mut items: Vec<Item> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if full_mono(&lines[i].0) {
            let mut last = i;
            let mut k = i + 1;
            while k < lines.len() {
                if full_mono(&lines[k].0) {
                    if !brk[last + 1..=k].iter().all(|b| *b) {
                        break;
                    }
                    last = k;
                } else if !lines[k].0.is_empty() {
                    break;
                }
                k += 1;
            }
            if last > i {
                if lines[i..=last].iter().flat_map(|l| &l.0).any(|s| s.spoiler) {
                    // A run that holds a spoiler stays text: a code block cannot hide it.
                    for l in &lines[i..=last] {
                        items.push(Item::Line(l.0.clone(), l.1));
                    }
                } else {
                    items.push(Item::Mono(lines[i..=last].to_vec(), brk[i]));
                }
                i = last + 1;
                continue;
            }
        }
        items.push(Item::Line(lines[i].0.clone(), lines[i].1));
        i += 1;
    }
    let mut blocks = Vec::new();
    let mut text: Vec<Vec<Span>> = Vec::new();
    let mut code: Option<OpenFence> = None;
    let flush_text = |text: &mut Vec<Vec<Span>>, blocks: &mut Vec<Block>| {
        // Blank lines around a code block belong to neither side.
        let blank = |l: &Vec<Span>| line_text(l).trim().is_empty();
        let lead = text.iter().take_while(|l| blank(l)).count();
        text.drain(..lead);
        while text.last().is_some_and(blank) {
            text.pop();
        }
        if text.is_empty() {
            return;
        }
        let mut spans: Vec<Span> = Vec::new();
        for (n, line) in text.drain(..).enumerate() {
            if n > 0 {
                push_merged(
                    &mut spans,
                    Span {
                        text: "\n".into(),
                        ..Span::default()
                    },
                );
            }
            for s in line {
                push_merged(&mut spans, s);
            }
        }
        blocks.push(Block::Text {
            spans,
            jumbo: rt.jumbo,
            more: false,
        });
    };
    // A block ends: as a code block, unless a spoiler hides something in it. A Code block has no
    // spoiler, so its lines stay text with their spans (fences and all).
    let finish = |open: OpenFence, text: &mut Vec<Vec<Span>>, blocks: &mut Vec<Block>| {
        if open.raw.iter().flatten().any(|s| s.spoiler) {
            text.extend(open.raw);
            return;
        }
        if let Some(lead) = open.lead {
            text.push(vec![Span {
                text: lead,
                ..Span::default()
            }]);
        }
        flush_text(text, blocks);
        blocks.push(Block::Code {
            lang: open.lang,
            code: open.body.join("\n"),
        });
    };
    for item in items {
        let (line, start) = match item {
            Item::Mono(lines, broke) => {
                if let Some(open) = &mut code {
                    // Monospace lines inside an open fence are lines of its code.
                    for (l, at) in lines {
                        let t = with_tabs(&line_text(&l), at, &rt.tabs);
                        let cut = leading_spaces(&t).min(open.indent);
                        open.body.push(t[cut..].to_owned());
                        open.raw.push(l);
                    }
                    continue;
                }
                flush_text(&mut text, &mut blocks);
                let mut lines: Vec<String> = lines
                    .into_iter()
                    .map(|(l, at)| with_tabs(&line_text(&l), at, &rt.tabs))
                    .collect();
                // The first line is the language when it is a known tag alone and something
                // follows (no fence says so here: any other word is a line of the code).
                let lang = (lines.len() > 1 && !broke)
                    .then(|| lines[0].trim())
                    .filter(|w| MONO_LANGS.contains(&w.to_ascii_lowercase().as_str()))
                    .map(str::to_owned)
                    .unwrap_or_default();
                if !lang.is_empty() {
                    lines.remove(0);
                }
                blocks.push(Block::Code {
                    lang,
                    code: lines.join("\n"),
                });
                continue;
            }
            Item::Line(line, start) => (line, start),
        };
        let t = line_text(&line);
        match code.take() {
            Some(mut open) => {
                open.raw.push(line.clone());
                if let Some(closing) = fence_close(&t, &line, &open, start, &rt.tabs) {
                    if let Closing::Text(at) = closing {
                        // `code` ``` on the closing line: tabs first, then the indent.
                        let b = with_tabs(&t[..at], start, &rt.tabs);
                        let cut = leading_spaces(&b).min(open.indent);
                        open.body.push(b[cut..].trim_end().to_owned());
                    }
                    finish(open, &mut text, &mut blocks);
                } else {
                    let t = with_tabs(&t, start, &rt.tabs);
                    let cut = leading_spaces(&t).min(open.indent);
                    open.body.push(t[cut..].to_owned());
                    code = Some(open);
                }
            }
            None => match fence_open(&t, &line, start, &rt.tabs) {
                Some((_, Opening::OneLine(_))) if line.iter().any(|s| s.spoiler) => {
                    text.push(line);
                }
                Some((lead, Opening::OneLine(inner))) => {
                    if let Some(lead) = lead {
                        text.push(vec![Span {
                            text: lead,
                            ..Span::default()
                        }]);
                    }
                    flush_text(&mut text, &mut blocks);
                    blocks.push(Block::Code {
                        lang: String::new(),
                        code: inner,
                    });
                }
                Some((_, Opening::Fence(mut open))) => {
                    open.raw.push(line);
                    code = Some(open);
                }
                None => text.push(line),
            },
        }
    }
    if let Some(open) = code {
        finish(open, &mut text, &mut blocks);
    }
    flush_text(&mut text, &mut blocks);
    if rt.more {
        match blocks.last_mut() {
            Some(Block::Text { more, .. }) => *more = true,
            // The cut falls in a code block (or the text is empty): the mark rides on an empty
            // text block, which the client ends with its own ellipsis.
            _ => blocks.push(Block::Text {
                spans: Vec::new(),
                jumbo: false,
                more: true,
            }),
        }
    }
    blocks
}

fn push_merged(spans: &mut Vec<Span>, span: Span) {
    match spans.last_mut() {
        Some(last) if same_style(last, &span) => last.text.push_str(&span.text),
        _ => spans.push(span),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kourier_viewmodel::Span16;

    fn rt(html: &str, plain: &str) -> RichText {
        RichText {
            html: html.into(),
            plain: plain.into(),
            ..RichText::default()
        }
    }

    fn texts(spans: &[Span]) -> Vec<(&str, bool, bool, bool, Option<&str>)> {
        spans
            .iter()
            .map(|s| (s.text.as_str(), s.b, s.i, s.code, s.link.as_deref()))
            .collect()
    }

    #[test]
    fn styles_links_and_entities_become_runs() {
        let r = rt(
            "<b>bold <i>both</i></b> &amp;&nbsp;<a href=\"https://a.example/?x=1&amp;y=2\">link</a><br/><code>c</code>",
            "bold both & link\nc",
        );
        assert_eq!(
            texts(&spans(&r)),
            vec![
                ("bold ", true, false, false, None),
                ("both", true, true, false, None),
                (" & ", false, false, false, None),
                (
                    "link",
                    false,
                    false,
                    false,
                    Some("https://a.example/?x=1&y=2")
                ),
                ("\n", false, false, false, None),
                ("c", false, false, true, None),
            ]
        );
    }

    #[test]
    fn a_mention_is_no_link_and_a_spoiler_hides_its_link() {
        let r = rt("<a href=\"kourier:mention/0\">@Olena</a>", "@Olena");
        let s = spans(&r);
        assert!(s[0].mention && s[0].link.is_none());
        // The reader draws the html it is given: here a link a spoiler covers in part, by hand.
        // `richtext::render` never writes such html (a partly spoiled link is no link on any
        // part, see `a_partly_spoiled_link_has_no_href_on_any_span`), so "d" keeps its link only
        // in this hand-made input.
        let mut r = rt("ab<a href=\"https://x.example/\">cd</a>", "abcd");
        r.spoilers = vec![Span16 { start: 1, len: 2 }];
        let s = spans(&r);
        let got: Vec<_> = s
            .iter()
            .map(|s| (s.text.as_str(), s.spoiler, s.link.is_some()))
            .collect();
        assert_eq!(
            got,
            vec![("a", false, false), ("bc", true, false), ("d", false, true)]
        );
    }

    #[test]
    fn spoiler_ranges_count_utf16_units() {
        // "😀" is two UTF-16 units: the spoiler starting at 2 covers "x".
        let mut r = rt("😀x", "😀x");
        r.spoilers = vec![Span16 { start: 2, len: 1 }];
        let s = spans(&r);
        assert_eq!(s.len(), 2);
        assert!(!s[0].spoiler && s[1].spoiler && s[1].text == "x");
    }

    #[test]
    fn fenced_code_becomes_its_own_block() {
        let r = rt(
            "Look:<br/>```rust<br/>fn&nbsp;main()&nbsp;{}<br/>&nbsp;&nbsp;&nbsp;&nbsp;x<br/>```<br/>done",
            "",
        );
        let blocks = text_blocks(&r);
        assert_eq!(blocks.len(), 3, "{blocks:?}");
        assert!(matches!(&blocks[0], Block::Text { spans, .. } if spans[0].text == "Look:"));
        assert!(
            matches!(&blocks[1], Block::Code { lang, code } if lang == "rust" && code == "fn main() {}\n    x")
        );
        assert!(matches!(&blocks[2], Block::Text { spans, .. } if spans[0].text == "done"));
    }

    #[test]
    fn an_unclosed_fence_runs_to_the_end_and_one_liners_are_blocks() {
        let blocks = text_blocks(&rt("```<br/>a<br/>b", ""));
        assert!(
            matches!(&blocks[..], [Block::Code { lang, code }] if lang.is_empty() && code == "a\nb")
        );
        let blocks = text_blocks(&rt("```x = 1```", ""));
        assert!(matches!(&blocks[..], [Block::Code { code, .. }] if code == "x = 1"));
        let blocks = text_blocks(&rt("plain", ""));
        assert!(matches!(&blocks[..], [Block::Text { spans, .. }] if spans.len() == 1));
    }

    #[test]
    fn unknown_markup_is_dropped_or_kept_as_text() {
        let s = spans(&rt("<u>x</u>&bogus; a<b", ""));
        let all: String = s.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(all, "x&bogus; a<b");
    }

    fn code_of(blocks: &[Block]) -> Vec<(&str, &str)> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Code { lang, code } => Some((lang.as_str(), code.as_str())),
                _ => None,
            })
            .collect()
    }

    // semantics-engine-fence-info-and-long-fences
    #[test]
    fn fences_are_read_as_commonmark_does() {
        // A one-word info string is the language, cut at a comma.
        let b = text_blocks(&rt("```rust,ignore<br/>x<br/>```", ""));
        assert_eq!(code_of(&b), [("rust", "x")]);
        let b = text_blocks(&rt("``` js<br/>x<br/>```", ""));
        assert_eq!(code_of(&b), [("js", "x")]);
        // Any other text after the run is the first line, nothing typed is lost (WhatsApp's form).
        let b = text_blocks(&rt("```rust title=a<br/>x<br/>```", ""));
        assert_eq!(code_of(&b), [("", "rust title=a\nx")]);
        let b = text_blocks(&rt("```SELECT * FROM t<br/>WHERE x```", ""));
        assert_eq!(code_of(&b), [("", "SELECT * FROM t\nWHERE x")]);
        let b = text_blocks(&rt("```{\"a\": 1,<br/> \"b\": 2}```", ""));
        assert_eq!(code_of(&b), [("", "{\"a\": 1,\n \"b\": 2}")]);
        // Tildes, and up to three spaces of indent that the block's lines lose.
        let b = text_blocks(&rt(
            "&nbsp;&nbsp;~~~py<br/>&nbsp;&nbsp;a = 1<br/>&nbsp;b<br/>~~~",
            "",
        ));
        let b2 = text_blocks(&rt("  ~~~py<br/>  a = 1<br/> b<br/>~~~", ""));
        assert_eq!(code_of(&b2), [("py", "a = 1\nb")], "{b:?}");
        // A tilde fence is not closed by backticks, nor a longer one by a shorter run.
        let b = text_blocks(&rt("~~~<br/>```<br/>x<br/>~~~", ""));
        assert_eq!(code_of(&b), [("", "```\nx")]);
        // Four spaces in is no fence.
        let b = text_blocks(&rt("    ```<br/>x", ""));
        assert!(code_of(&b).is_empty());
    }

    // interop-four-backtick-fence-split-wrongly
    #[test]
    fn a_long_fence_holds_a_shorter_one() {
        let b = text_blocks(&rt("````md<br/>```<br/>x<br/>```<br/>````", ""));
        assert_eq!(b.len(), 1, "{b:?}");
        assert_eq!(code_of(&b), [("md", "```\nx\n```")]);
        // A closing line may be longer, and may not carry a word.
        let b = text_blocks(&rt("```<br/>a<br/>``` x<br/>b<br/>`````<br/>after", ""));
        assert_eq!(code_of(&b), [("", "a\n``` x\nb")]);
    }

    // interop-inline-code-leaves-fence-at-line-start
    #[test]
    fn backticks_of_a_code_run_are_no_fence() {
        let b = text_blocks(&rt("<code>```</code> opens a block<br/>second line", ""));
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(b.len(), 1);
        // Nor a closing line.
        let b = text_blocks(&rt("```<br/>a<br/><code>```</code><br/>b<br/>```", ""));
        assert_eq!(code_of(&b), [("", "a\n```\nb")]);
    }

    fn all_text(blocks: &[Block]) -> String {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Text { spans, .. } => {
                    Some(spans.iter().map(|s| s.text.as_str()).collect::<String>())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    // robust-engine-entity-slice-mid-char, receive-entity-slice-panic-cyrillic-apostrophe
    #[test]
    fn an_entity_after_multibyte_text_does_not_panic() {
        for (html, plain, want) in [
            ("п&#39;ятниця", "п'ятниця", "п'ятниця"),
            ("комп&#39;ютер", "комп'ютер", "комп'ютер"),
            ("&amp;Привіт", "&Привіт", "&Привіт"),
            ("a &nbsp;😀😀", "a  😀😀", "a  😀😀"),
            ("R&amp;😀😀", "R&😀😀", "R&😀😀"),
            ("&ампер; x", "&ампер; x", "&ампер; x"),
        ] {
            let blocks = text_blocks(&rt(html, plain));
            assert_eq!(all_text(&blocks), want, "{html}");
        }
        let s = spans(&rt("<a href=\"https://x.y/?a=1&amp;b=привіт\">l</a>", "l"));
        assert_eq!(s[0].link.as_deref(), Some("https://x.y/?a=1&b=привіт"));
    }

    // robust-engine-leading-blank-lines-remove0-quadratic
    #[test]
    fn many_leading_blank_lines_are_dropped_at_once() {
        let start = std::time::Instant::now();
        let blocks = text_blocks(&rt(&format!("{}x", "<br/>".repeat(100_000)), ""));
        assert_eq!(all_text(&blocks), "x");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
    }

    // receive-read-more-cut-in-code-loses-more
    #[test]
    fn a_read_more_cut_is_marked_without_the_ellipsis() {
        let mut r = rt("```<br/>a<br/>b…", "```\na\nb");
        r.more = true;
        let b = text_blocks(&r);
        assert_eq!(code_of(&b), [("", "a\nb")]);
        assert!(
            matches!(b.last(), Some(Block::Text { spans, more: true, .. }) if spans.is_empty()),
            "{b:?}"
        );
        let mut r = rt("some words…", "some words");
        r.more = true;
        let b = text_blocks(&r);
        assert!(
            matches!(&b[..], [Block::Text { spans, more: true, .. }] if spans[0].text == "some words"),
            "{b:?}"
        );
    }

    // receive-list-item-fence-closing-opens-new-block
    #[test]
    fn a_fence_after_a_list_marker_is_a_block_of_the_item() {
        let b = text_blocks(&rt(
            "- ```bash<br/>&nbsp;&nbsp;ls<br/>&nbsp;&nbsp;```<br/>Done.",
            "",
        ));
        assert_eq!(code_of(&b), [("bash", "ls")], "{b:?}");
        assert_eq!(all_text(&b), "-|Done.");
        let b = text_blocks(&rt(
            "1. ```py<br/>&nbsp;&nbsp;&nbsp;a = 1<br/>&nbsp;&nbsp;&nbsp;&nbsp;b<br/>&nbsp;&nbsp;&nbsp;```",
            "",
        ));
        assert_eq!(code_of(&b), [("py", "a = 1\n b")], "{b:?}");
        // Not a list marker: no space after it.
        let b = text_blocks(&rt("-```x<br/>y", ""));
        assert!(code_of(&b).is_empty());
    }

    // receive-tabs-in-code-become-spaces
    #[test]
    fn tabs_in_code_stay_tabs() {
        let text = kourier_model::Text::plain("a\tb\n```make\nall:\n\tcc x.c\n```");
        let r = kourier_viewmodel::richtext::render(&text, &kourier_viewmodel::NameMap::default());
        let b = text_blocks(&r);
        assert_eq!(code_of(&b), [("make", "all:\n\tcc x.c")], "{b:?}");
        // Outside code a tab is still four spaces, and the plain text did not change.
        assert_eq!(all_text(&b), "a    b");
        assert!(r.plain.contains("a    b"));
        // After characters of two UTF-16 units, and inside a run of monospace lines.
        let text = kourier_model::Text::plain("😀\t😀\n```\n😀\tx\n\t\ty\n```");
        let r = kourier_viewmodel::richtext::render(&text, &kourier_viewmodel::NameMap::default());
        assert_eq!(code_of(&text_blocks(&r)), [("", "😀\tx\n\t\ty")]);
        assert_eq!(all_text(&text_blocks(&r)), "😀    😀");
    }

    // receive-whatsapp-fence-arrives-as-mono-not-code
    #[test]
    fn whole_lines_of_monospace_are_a_code_block() {
        let b = text_blocks(&rt(
            "look:<br/><code>rust<br/>fn main() {}<br/>x</code><br/>after",
            "",
        ));
        assert_eq!(code_of(&b), [("rust", "fn main() {}\nx")], "{b:?}");
        assert_eq!(all_text(&b), "look:|after");
        // No language: the first line is code, also one word that names none.
        let b = text_blocks(&rt("<code>fn main() {}<br/>x = 1</code>", ""));
        assert_eq!(code_of(&b), [("", "fn main() {}\nx = 1")]);
        let b = text_blocks(&rt("<code>hello<br/>world</code>", ""));
        assert_eq!(code_of(&b), [("", "hello\nworld")]);
        let b = text_blocks(&rt("<code>Python<br/>x = 1</code>", ""));
        assert_eq!(code_of(&b), [("Python", "x = 1")]);
        // One line of monospace, or monospace inside a line, is no block.
        let b = text_blocks(&rt("a <code>b</code><br/><code>c</code>", ""));
        assert!(code_of(&b).is_empty(), "{b:?}");
        let b = text_blocks(&rt("<code>a</code> b<br/><code>c</code> d", ""));
        assert!(code_of(&b).is_empty());
    }

    // receive-whatsapp-close-line-keeps-indent
    #[test]
    fn the_closing_line_of_the_whatsapp_form_loses_the_indent() {
        let b = text_blocks(&rt(
            "&nbsp;&nbsp;```<br/>&nbsp;&nbsp;a<br/>&nbsp;&nbsp;b```",
            "",
        ));
        assert_eq!(code_of(&b), [("", "a\nb")]);
    }

    // Round 3 findings.
    fn render_text(text: &kourier_model::Text) -> Vec<Block> {
        let r = kourier_viewmodel::richtext::render(text, &kourier_viewmodel::NameMap::default());
        text_blocks(&r)
    }

    fn ranged(body: &str, ranges: &[(u32, u32, kourier_model::RangeKind)]) -> kourier_model::Text {
        kourier_model::Text {
            body: body.into(),
            ranges: ranges
                .iter()
                .map(|(start, len, kind)| kourier_model::TextRange {
                    start: *start,
                    len: *len,
                    kind: kind.clone(),
                })
                .collect(),
        }
    }

    // A link any part of which is under a spoiler is no link on any part (richtext::render).
    #[test]
    fn a_partly_spoiled_link_has_no_href_on_any_span() {
        use kourier_model::RangeKind::Spoiler;
        let b = render_text(&ranged(
            "see https://secret.example/token",
            &[(27, 5, Spoiler)],
        ));
        let Block::Text { spans, .. } = &b[0] else {
            panic!("{b:?}")
        };
        assert!(spans.iter().all(|s| s.link.is_none()), "{spans:?}");
        assert!(spans.iter().any(|s| s.spoiler && s.text == "token"));
        assert_eq!(all_text(&b), "see https://secret.example/token");
        // Beside a spoiler, not under it, the link stays.
        let b = render_text(&ranged("https://e.example/ secret", &[(19, 6, Spoiler)]));
        let Block::Text { spans, .. } = &b[0] else {
            panic!("{b:?}")
        };
        assert!(spans.iter().any(|s| s.link.is_some()), "{spans:?}");
    }

    // Round 5: an outer link keeps no href when an inner link is spoiled (privacy).
    #[test]
    fn receive_nested_link_outer_keeps_href_when_inner_spoiled() {
        use kourier_model::RangeKind::{Link, Spoiler};
        let b = render_text(&ranged(
            "https://a.example/token",
            &[
                (0, 23, Link("https://a.example/token".into())),
                (17, 6, Link("https://b.example/".into())),
                (17, 6, Spoiler),
            ],
        ));
        let Block::Text { spans, .. } = &b[0] else {
            panic!("{b:?}")
        };
        assert!(spans.iter().all(|s| s.link.is_none()), "{spans:?}");
        assert_eq!(all_text(&b), "https://a.example/token");
    }

    // Round 5: the "Read more" cut keeps no link whose address a spoiler after the cut covers.
    #[test]
    fn receive_readmore_cut_keeps_link_whole_text_drops() {
        use kourier_model::RangeKind::{Link, Spoiler};
        let link = || Link("https://x.example/s".into());
        let t = ranged(
            &format!("click {} here", "a".repeat(1000)),
            &[(0, 5, link()), (1007, 4, link()), (1007, 4, Spoiler)],
        );
        let r = kourier_viewmodel::readmore::render_limited(
            &t,
            &kourier_viewmodel::NameMap::default(),
            kourier_viewmodel::readmore::INITIAL,
        );
        assert!(r.more);
        let b = text_blocks(&r);
        let Block::Text { spans, .. } = &b[0] else {
            panic!("{b:?}")
        };
        assert!(spans.iter().all(|s| s.link.is_none()), "{spans:?}");
    }

    // A run any of whose marks is code a person marked is no fence, not only when the first is
    // (round 5: the composer's writer keeps no backslash before such a run).
    #[test]
    fn a_run_with_a_code_mark_past_its_first_is_no_fence() {
        use kourier_model::RangeKind::Mono;
        for (body, at) in [("```", 2u32), ("````", 3), ("```rust", 1), ("~~~", 1)] {
            let b = render_text(&ranged(body, &[(at, 1, Mono)]));
            assert!(code_of(&b).is_empty(), "{body:?}: {b:?}");
            assert_eq!(all_text(&b), body, "{b:?}");
        }
        // Without the mark the same line opens a block.
        assert!(!code_of(&render_text(&ranged("```rust", &[]))).is_empty());
    }

    // receive-mono-run-under-spoiler-shown-in-clear
    #[test]
    fn receive_mono_run_under_spoiler_shown_in_clear() {
        use kourier_model::RangeKind::{Mono, Spoiler};
        let b = render_text(&ranged("a = 1\nb = 2", &[(0, 11, Mono), (0, 11, Spoiler)]));
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(all_text(&b), "a = 1\nb = 2");
        let Block::Text { spans, .. } = &b[0] else {
            panic!("{b:?}")
        };
        assert!(
            spans
                .iter()
                .filter(|s| s.text != "\n")
                .all(|s| s.spoiler && s.code)
        );
        // A fence with a spoiler in it, and a one-line block, stay hidden text.
        let b = render_text(&ranged("```\nk\nv\n```", &[(0, 11, Spoiler)]));
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(all_text(&b), "```\nk\nv\n```");
        let b = render_text(&ranged("```k```", &[(3, 1, Spoiler)]));
        assert!(code_of(&b).is_empty(), "{b:?}");
        // Without the spoiler both are blocks.
        let b = render_text(&ranged("a = 1\nb = 2", &[(0, 11, Mono)]));
        assert_eq!(code_of(&b), [("", "a = 1\nb = 2")]);
    }

    // receive-composer-inline-code-after-backtick-run-opens-fence
    #[test]
    fn receive_composer_inline_code_after_backtick_run_opens_fence() {
        use kourier_model::RangeKind::Mono;
        let t = ranged(
            "``` and ~~~ both open a code block\nUse them on a line of their own.",
            &[(8, 3, Mono)],
        );
        let b = render_text(&t);
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(b.len(), 1);
        let b = render_text(&ranged("``` rust\nx", &[(4, 4, Mono)]));
        assert!(code_of(&b).is_empty(), "{b:?}");
        // A monospace run BEFORE the info string's end is not in the rest; a tilde fence
        // takes inline code in its info string.
        let b = render_text(&ranged("~~~ a\nx\n~~~", &[(4, 1, Mono)]));
        assert_eq!(code_of(&b).len(), 1);
    }

    // receive-mono-lines-inside-open-fence-reopen-a-fence
    #[test]
    fn receive_mono_lines_inside_open_fence_reopen_a_fence() {
        use kourier_model::RangeKind::Mono;
        let b = render_text(&ranged("```\na\nb\n```\nafter", &[(4, 3, Mono)]));
        assert_eq!(code_of(&b), [("", "a\nb")], "{b:?}");
        assert_eq!(all_text(&b), "after");
        assert_eq!(b.len(), 2);
    }

    // receive-two-whatsapp-blocks-merge-second-language-becomes-code
    #[test]
    fn receive_two_whatsapp_blocks_merge_second_language_becomes_code() {
        use kourier_model::RangeKind::Mono;
        let t = ranged(
            "rust\nfn a() {}\n\npython\nx = 1",
            &[(0, 14, Mono), (16, 12, Mono)],
        );
        let b = render_text(&t);
        assert_eq!(
            code_of(&b),
            [("rust", "fn a() {}"), ("python", "x = 1")],
            "{b:?}"
        );
        // One range over a blank line is one block.
        let b = render_text(&ranged("rust\nfn a() {}\n\nx = 1", &[(0, 21, Mono)]));
        assert_eq!(code_of(&b), [("rust", "fn a() {}\n\nx = 1")], "{b:?}");
        // The same from the markup (Telegram's two pre blocks).
        let b = text_blocks(&rt(
            "<code>rust<br/>fn a() {}</code><br/><br/><code>python<br/>x = 1</code>",
            "",
        ));
        assert_eq!(
            code_of(&b),
            [("rust", "fn a() {}"), ("python", "x = 1")],
            "{b:?}"
        );
    }

    // receive-two-single-mono-paragraphs-become-a-block
    #[test]
    fn receive_two_single_mono_paragraphs_become_a_block() {
        use kourier_model::RangeKind::Mono;
        let b = render_text(&ranged("a\n\nb", &[(0, 1, Mono), (3, 1, Mono)]));
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(all_text(&b), "a\n\nb");
        let b = text_blocks(&rt("<code>a</code><br/><br/><code>b</code>", ""));
        assert!(code_of(&b).is_empty(), "{b:?}");
    }

    // robust-blocks-whatsapp-close-line-tab-offset
    #[test]
    fn robust_blocks_whatsapp_close_line_tab_offset() {
        let b = render_text(&kourier_model::Text::plain("  ```\n  x\n  a\tb```"));
        assert_eq!(code_of(&b), [("", "x\na\tb")], "{b:?}");
        let b = render_text(&kourier_model::Text::plain("  ```\n  x\n  a\t  b```"));
        assert_eq!(code_of(&b), [("", "x\na\t  b")], "{b:?}");
    }

    // receive-whatsapp-closer-tab-lost-after-indent-cut
    #[test]
    fn receive_whatsapp_closer_tab_lost_after_indent_cut() {
        let b = render_text(&kourier_model::Text::plain(
            "- ```make\n  all:\n  \tcc x.c```",
        ));
        assert_eq!(code_of(&b), [("make", "all:\n\tcc x.c")], "{b:?}");
        let b = render_text(&kourier_model::Text::plain("  ```\n  \tx```"));
        assert_eq!(code_of(&b), [("", "\tx")], "{b:?}");
    }

    // receive-tabs-not-restored-in-one-line-and-first-line-forms
    #[test]
    fn receive_tabs_not_restored_in_one_line_and_first_line_forms() {
        for (plain, want) in [
            ("```a\tb```", "a\tb"),
            ("```a\tb\nc```", "a\tb\nc"),
            ("```\tx = 1\n\ty = 2```", "\tx = 1\n\ty = 2"),
            ("``` x = 1\n```", "x = 1"),
        ] {
            let b = render_text(&kourier_model::Text::plain(plain));
            assert_eq!(code_of(&b), [("", want)], "{plain:?}: {b:?}");
        }
    }

    // Round 4 findings.

    // robust-spans-spoiler-scan-per-char
    #[test]
    fn robust_spans_spoiler_scan_per_char() {
        let mut t = rt(&"a<br/>".repeat(50_000), &"a\n".repeat(50_000));
        t.spoilers = (0..50_000u32)
            .map(|k| Span16 {
                start: 2 * k,
                len: 1,
            })
            .collect();
        let started = std::time::Instant::now();
        let b = text_blocks(&t);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
        assert_eq!(b.len(), 1);
        // Unsorted and overlapping ranges still hide exactly their units.
        let mut r = rt("abcd", "abcd");
        r.spoilers = vec![Span16 { start: 2, len: 1 }, Span16 { start: 0, len: 2 }];
        let s = spans(&r);
        let got: Vec<_> = s.iter().map(|x| (x.text.as_str(), x.spoiler)).collect();
        assert_eq!(got, [("abc", true), ("d", false)]);
    }

    // receive-spoiler-line-splits-one-mono-range
    #[test]
    fn receive_spoiler_line_splits_one_mono_range() {
        use kourier_model::RangeKind::{Mono, Spoiler};
        for sp in [(12, 5), (0, 5)] {
            let b = render_text(&ranged(
                "a = 1\nb = 2\nc = 3",
                &[(0, 17, Mono), (sp.0, sp.1, Spoiler)],
            ));
            assert!(code_of(&b).is_empty(), "{b:?}");
            assert_eq!(b.len(), 1, "{b:?}");
            assert_eq!(all_text(&b), "a = 1\nb = 2\nc = 3");
        }
    }

    // receive-leading-break-mono-run-first-line-taken-as-lang
    #[test]
    fn receive_leading_break_mono_run_first_line_taken_as_lang() {
        use kourier_model::RangeKind::Mono;
        let b = render_text(&ranged("\nmake\nmake install\n", &[(0, 19, Mono)]));
        assert_eq!(code_of(&b), [("", "make\nmake install")], "{b:?}");
        let b = render_text(&ranged("Build:\nmake\nmake install", &[(6, 18, Mono)]));
        assert_eq!(code_of(&b), [("", "make\nmake install")], "{b:?}");
        // The language form still names the language.
        let b = render_text(&ranged("make\nmake install", &[(0, 17, Mono)]));
        assert_eq!(code_of(&b), [("make", "make install")], "{b:?}");
    }

    // receive-two-inline-triple-backtick-spans-one-block
    #[test]
    fn receive_two_inline_triple_backtick_spans_one_block() {
        let line = "```npm install``` then ```npm start```";
        let b = render_text(&kourier_model::Text::plain(line));
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(all_text(&b), line);
        let b = text_blocks(&rt(line, ""));
        assert!(code_of(&b).is_empty(), "{b:?}");
        let b = render_text(&kourier_model::Text::plain("```a`b```"));
        assert_eq!(code_of(&b), [("", "a`b")]);
    }

    // receive-one-line-block-keeps-separating-spaces
    #[test]
    fn receive_one_line_block_keeps_separating_spaces() {
        let b = render_text(&kourier_model::Text::plain("``` x = 1 ```"));
        assert_eq!(code_of(&b), [("", "x = 1")], "{b:?}");
        let b = render_text(&kourier_model::Text::plain("```\tx = 1\t```"));
        assert_eq!(code_of(&b), [("", "\tx = 1")], "{b:?}");
    }

    // Round 6: what the composer sends, as a receiver draws it.

    fn composed(raw: &str) -> Vec<Block> {
        use kourier_viewmodel::markdown_in::{Allow, parse};
        render_text(&parse(raw, Allow::ALL).expect("a text"))
    }

    fn spoiled(blocks: &[Block]) -> String {
        blocks
            .iter()
            .flat_map(|b| match b {
                Block::Text { spans, .. } => spans.as_slice(),
                _ => &[],
            })
            .filter(|s| s.spoiler)
            .map(|s| s.text.as_str())
            .collect()
    }

    #[test]
    fn fence_trailing_blank_code_span_drops_fence_backslash() {
        for raw in ["\\```x ` `", "\\```x `\u{a0}`"] {
            let b = composed(raw);
            assert!(code_of(&b).is_empty(), "{raw:?}");
            assert_eq!(all_text(&b), "\\```x", "{raw:?}");
        }
    }

    #[test]
    fn fence_one_line_fence_with_spoiler_keeps_stray_backslash() {
        let b = composed("\\```a ||b|| ```");
        assert!(code_of(&b).is_empty());
        assert_eq!(all_text(&b), "```a b ```");
        assert_eq!(spoiled(&b), "b");
        let b = composed("\\```py ||x||");
        assert!(code_of(&b).is_empty());
        assert_eq!(
            (all_text(&b).as_str(), spoiled(&b).as_str()),
            ("```py x", "x")
        );
        // A spoiler past the block's closing line: the backslash stays, so no block either.
        let b = composed("\\```py\na```\n||x||");
        assert!(code_of(&b).is_empty());
        assert_eq!(all_text(&b), "\\```py\na```\nx");
    }

    #[test]
    fn fence_tilde_kept_backslash_after_three_marks_still_fences() {
        let b = composed("*~~~\\~x*\nnext");
        assert!(code_of(&b).is_empty());
        assert_eq!(all_text(&b), "~~~~x\nnext");
        let b = composed("[~~~\\~x](https://e.example)");
        assert!(code_of(&b).is_empty());
        assert_eq!(all_text(&b), "~~~~x");
    }

    #[test]
    fn a_run_with_a_styled_mark_is_no_fence() {
        use kourier_model::RangeKind;
        for kind in [
            RangeKind::Bold,
            RangeKind::Italic,
            RangeKind::Strike,
            RangeKind::Spoiler,
            RangeKind::Link("https://e.example/".into()),
        ] {
            let b = render_text(&ranged("```py\nx", &[(1, 1, kind.clone())]));
            assert!(code_of(&b).is_empty(), "{kind:?}");
            let b = render_text(&ranged("- ~~~\nx", &[(2, 3, kind.clone())]));
            assert!(code_of(&b).is_empty(), "{kind:?}");
        }
        // A closing run whose first mark is styled closes nothing: the block runs on.
        let b = render_text(&ranged("```\nx\n```\ny", &[(6, 3, RangeKind::Bold)]));
        assert_eq!(code_of(&b), [("", "x\n```\ny")]);
        let b = render_text(&ranged("```\nx```\ny", &[(5, 3, RangeKind::Italic)]));
        assert_eq!(code_of(&b), [("", "x```\ny")]);
    }

    /// Raw Markdown a person might type, of the tokens that matter to code blocks.
    const PARITY_TOKENS: &[&str] = &[
        "```",
        "````",
        "~~~",
        "`",
        "\\",
        "||",
        "*",
        "**",
        "_",
        "~~",
        " ",
        "   ",
        "    ",
        "\n",
        "\n\n",
        "x",
        "rust",
        "py,x",
        "a b",
        "[l](https://e.example/)",
        "https://e.example/p",
        "https://e.example/",
        "e.example/",
        "- ",
        "> ",
        "1. ",
        "\u{a0}",
        "\u{2028}",
    ];

    const PARITY_CASES: usize = 10_000;

    /// Whether a receiver reads the line `l` as a one-line block (`fence_open`'s form).
    fn one_line_form(l: &str) -> bool {
        let sp = leading_spaces(l);
        let at = if sp <= 3 && run_at(l, sp).is_some() {
            sp
        } else if let Some((_, col)) = list_marker(l) {
            col
        } else {
            return false;
        };
        let Some(('`', len, rest)) = run_at(l, at) else {
            return false;
        };
        let tail = rest.trim_end();
        let run = tail.chars().rev().take_while(|c| *c == '`').count();
        run >= len && run < tail.chars().count() && !has_run_of(&tail[..tail.len() - run], len)
    }

    /// Whether a typed line opens a fence after a list item's marker and a later line that is
    /// not blank stands less far in than the item's text.
    fn list_item_ends(lines: &[&str]) -> bool {
        lines.iter().enumerate().any(|(i, l)| {
            list_marker(l).is_some_and(|(_, col)| {
                run_at(l, col).is_some()
                    && lines[i + 1..]
                        .iter()
                        .any(|m| !m.trim().is_empty() && leading_spaces(m) < col)
            })
        })
    }

    /// Whether a typed line four or more spaces in starts with a run of three backticks or
    /// tildes.
    fn indented_in_a_list(lines: &[&str]) -> bool {
        lines.iter().any(|l| {
            let sp = leading_spaces(l);
            sp >= 4 && run_at(l, sp).is_some()
        })
    }

    /// Whether the typed line `l` does not start with a backtick but ends in three or more.
    fn text_then_run(l: &str) -> bool {
        let t = l.trim_end();
        let run = t.chars().rev().take_while(|c| *c == '`').count();
        run >= 3 && run < t.len() && !l.trim_start().starts_with('`')
    }

    /// Whether a typed line that does not start with a backtick but ends in three or more
    /// ([`text_then_run`]) comes after a typed line that opens a backtick fence where
    /// `fence_open` looks for one (up to three spaces in, or after a list item's marker): only
    /// there can a receiver close a block on it that CommonMark keeps open.
    fn text_then_closing_run(lines: &[&str]) -> bool {
        let opens = |l: &str| {
            let sp = leading_spaces(l);
            let at = if sp <= 3 && run_at(l, sp).is_some() {
                sp
            } else if let Some((_, col)) = list_marker(l) {
                col
            } else {
                return false;
            };
            matches!(run_at(l, at), Some(('`', _, _)))
        };
        lines
            .iter()
            .enumerate()
            .any(|(i, l)| text_then_run(l) && lines[..i].iter().any(|m| opens(m)))
    }

    /// Whether the typed line `l` starts with two list markers.
    fn two_list_markers(l: &str) -> bool {
        list_marker(l).is_some_and(|(_, col)| list_marker(&l[col..]).is_some())
    }

    /// What the composer reads from typed Markdown (`markdown_in::parse`) and what a receiver
    /// draws of it (`richtext::render`, then [`text_blocks`]) agree on the code blocks with what
    /// CommonMark reads (`markdown_in::typed_code_blocks`: the fenced blocks outside a block
    /// quote, in the receiver's form). Raw strings of up to 40 characters from
    /// [`PARITY_TOKENS`], a fixed seed (xorshift64), every kind allowed and every kind but
    /// monospace. Left out, by name, where the receiver differs from CommonMark on purpose:
    /// - `code_span_over_a_line_break`: a code span over a line break; a receiver draws
    ///   monospace over whole lines as a block (WhatsApp's and Telegram's form), and CommonMark
    ///   knows no such block.
    /// - `line_separator`: a block on either side and a U+2028 or U+2029 in the text; `richtext`
    ///   and a receiver break the line there, CommonMark does not (`a\u{2028}```` is a fence
    ///   for one and text for the other). The composer cannot add a backslash nobody typed.
    /// - `one_line_form`: a block on either side and a body line a receiver reads as the
    ///   one-line block ```` ```code``` ```` (WhatsApp's form, its closing run as long or longer);
    ///   CommonMark reads a code span there, or literal backticks.
    /// - `two_list_markers`: a block on either side and a typed line with two list markers
    ///   (`1. - ~~~`); a receiver reads one marker before a fence.
    /// - `list_item_ends`: a block on either side and a fence after a list item's marker with a
    ///   later line indented less than the item's text; CommonMark ends the item and its block
    ///   there, a receiver knows no containers and runs the block on.
    /// - `indented_in_a_list`: a block on either side and a line four or more spaces in that
    ///   starts with a run of three; inside a list item CommonMark reads a fence there, a
    ///   receiver (no containers) does not.
    /// - `text_then_closing_run`: a block on either side and a line that does not start with a
    ///   backtick but ends in three or more, after a typed line that opens a backtick fence; a
    ///   receiver closes a backtick fence there (WhatsApp's ```` code``` ````), CommonMark only
    ///   on a line of the run alone.
    ///
    /// A case that falls under more than one of the last four is counted under each. The
    /// intended blocks count only fences: the receiver's other blocks are filtered above.
    #[test]
    fn composer_and_receiver_agree_on_code_blocks() {
        use kourier_viewmodel::markdown_in::{Allow, parse, typed_code_blocks};
        use std::collections::BTreeMap;
        let mut x: u64 = 0x2f69_3a1c_5b07_d4e3;
        let mut next = |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        let no_mono = Allow {
            mono: false,
            ..Allow::ALL
        };
        let start = std::time::Instant::now();
        let (mut cases, mut with_block) = (0usize, 0usize);
        let mut left_out: BTreeMap<&str, usize> = BTreeMap::new();
        let mut failed: Vec<String> = Vec::new();
        for _ in 0..PARITY_CASES {
            let len = next(41);
            let mut raw = String::new();
            while raw.chars().count() < len {
                raw.push_str(PARITY_TOKENS[next(PARITY_TOKENS.len())]);
            }
            let raw: String = raw.chars().take(40).collect();
            for allow in [Allow::ALL, no_mono] {
                let Some(t) = parse(&raw, allow) else {
                    continue;
                };
                let breaks = |r: &kourier_model::TextRange| {
                    let s = r.start as usize;
                    t.body
                        .get(s..s + r.len as usize)
                        .is_some_and(|c| c.contains(['\n', '\u{2028}', '\u{2029}']))
                };
                if t.ranges
                    .iter()
                    .any(|r| r.kind == kourier_model::RangeKind::Mono && breaks(r))
                {
                    *left_out.entry("code_span_over_a_line_break").or_default() += 1;
                    continue;
                }
                let want = typed_code_blocks(&raw);
                let got: Vec<(String, String)> = code_of(&render_text(&t))
                    .into_iter()
                    .map(|(l, c)| (l.to_owned(), c.to_owned()))
                    .collect();
                let block = !got.is_empty() || !want.is_empty();
                if block && raw.contains(['\u{2028}', '\u{2029}']) {
                    *left_out.entry("line_separator").or_default() += 1;
                    continue;
                }
                if block && t.body.split('\n').any(one_line_form) {
                    *left_out.entry("one_line_form").or_default() += 1;
                    continue;
                }
                let typed: Vec<&str> = raw.split('\n').collect();
                for (name, out) in [
                    (
                        "two_list_markers",
                        typed.iter().any(|l| two_list_markers(l)),
                    ),
                    ("list_item_ends", list_item_ends(&typed)),
                    ("indented_in_a_list", indented_in_a_list(&typed)),
                    ("text_then_closing_run", text_then_closing_run(&typed)),
                ] {
                    if block && out {
                        *left_out.entry(name).or_default() += 1;
                    }
                }
                if block
                    && (typed.iter().any(|l| two_list_markers(l))
                        || list_item_ends(&typed)
                        || indented_in_a_list(&typed)
                        || text_then_closing_run(&typed))
                {
                    continue;
                }
                cases += 1;
                with_block += usize::from(block);
                if got != want {
                    failed.push(format!(
                        "{raw:?} mono {}: {got:?} want {want:?}",
                        allow.mono
                    ));
                }
            }
        }
        failed.sort_by_key(|f| f.chars().count());
        assert!(
            failed.is_empty(),
            "{} of {cases} disagree; the smallest: {:#?}",
            failed.len(),
            &failed[..failed.len().min(12)]
        );
        eprintln!(
            "parity: {cases} cases, {with_block} with a code block, left out {left_out:?}, {:?}",
            start.elapsed()
        );
    }

    // receive-autolink-blocks-text-form-close
    #[test]
    fn receive_autolink_blocks_text_form_close() {
        let b = render_text(&kourier_model::Text::plain(
            "```\ngit clone https://github.com/x/y```\nThen run make.",
        ));
        assert_eq!(b.len(), 2, "{}", b.len());
        assert!(
            matches!(&b[0], Block::Code { code, .. } if code == "git clone https://github.com/x/y")
        );
        let Block::Text { spans, .. } = &b[1] else {
            panic!("second block is not text")
        };
        assert_eq!(
            spans.iter().map(|s| s.text.as_str()).collect::<String>(),
            "Then run make."
        );
    }

    // fence-closing-fence-trailing-tab-or-nbsp
    #[test]
    fn fence_closing_fence_trailing_tab_or_nbsp() {
        // A tab or a no-break space after the run is code, not a close.
        for tail in ["\t", "\u{a0}", "\u{3000}"] {
            let b = render_text(&kourier_model::Text::plain(format!("```\nx\n```{tail}\ny")));
            assert_eq!(b.len(), 1, "{tail:?}");
            assert!(
                matches!(&b[0], Block::Code { code, .. } if code == &format!("x\n```{tail}\ny")),
                "{tail:?}"
            );
        }
        // Spaces after the run still close.
        let b = render_text(&kourier_model::Text::plain("```\nx\n```  \ny"));
        assert!(matches!(&b[0], Block::Code { code, .. } if code == "x"));
        assert_eq!(b.len(), 2);
        // The report's input: the escaped opener after the tab line is not a block.
        let b = render_text(&kourier_model::Text::plain(
            "```\na\n```\t\n```\n\\```py\nx",
        ));
        assert!(matches!(&b[0], Block::Code { code, .. } if code == "a\n```\t"));
        assert_eq!(b.len(), 2);
    }

    // receive-mention-in-spoiled-link-loses-its-link
    #[test]
    fn receive_mention_in_spoiled_link_loses_its_link() {
        use kourier_model::RangeKind::{Link, Mention, Spoiler};
        let m = kourier_model::text::MENTION_PLACEHOLDER;
        let b = render_text(&ranged(
            &format!("{m} docs"),
            &[
                (
                    0,
                    3,
                    Mention(kourier_model::UserId::parse("aci:olena").unwrap()),
                ),
                (0, 8, Link("https://e.example/".into())),
                (4, 4, Spoiler),
            ],
        ));
        let Block::Text { spans, .. } = &b[0] else {
            panic!("not text")
        };
        assert!(spans[0].mention);
        assert!(spans.iter().all(|s| s.link.is_none()));
    }

    // Round 7: the composer's fence mirror, end to end.

    // fence-refused-link-href-closing-run
    #[test]
    fn fence_refused_link_href_closing_run() {
        for raw in [
            "\\```py\nx [```](https://a@b.example/)\n||s||",
            "\\```\na\n[```](https://u@e.example/)\n||x||",
        ] {
            let b = composed(raw);
            assert!(code_of(&b).is_empty(), "{raw:?}: {b:?}");
        }
    }

    // fence-spoiled-href-link-closing-run
    #[test]
    fn fence_spoiled_href_link_closing_run() {
        for raw in [
            "\\```py\nx [```](https://e.example/)\n||[s](https://e.example/)||",
            "\\```py\nx [```](https://e.example/)\n||https://e.example/||",
        ] {
            let b = composed(raw);
            assert!(code_of(&b).is_empty(), "{raw:?}: {b:?}");
        }
    }

    // receive-composer-counts-link-receiver-drops
    #[test]
    fn receive_composer_counts_link_receiver_drops() {
        for raw in [
            "\\```\na\n[```](https://e.example/)\n||[x](https://e.example/)||",
            "\\```\na\n[```](https://f.example/)\n||[x](https://e.example/)||",
        ] {
            let b = composed(raw);
            assert!(code_of(&b).is_empty(), "{raw:?}: {b:?}");
            assert_eq!(spoiled(&b), "x", "{raw:?}");
        }
    }

    // fence-autolink-closing-run-escape-lost
    #[test]
    fn fence_autolink_closing_run_escape_lost() {
        // The address ends before the backticks, so the receiver closes on line 1 as the
        // composer's mirror does. Line 2 then opens a block for the receiver that holds the
        // escaped line, where CommonMark closes: the named `text_then_closing_run` difference.
        let b = composed("```\na https://e.example/```\n```\n\\```py\nx");
        assert_eq!(
            code_of(&b),
            [("", "a https://e.example/"), ("", "```py\nx")],
            "{b:?}"
        );
    }

    // fence-autolink-closing-run-stray-backslash
    #[test]
    fn fence_autolink_closing_run_stray_backslash() {
        // The kept backslash is the one that stops a block: without it a receiver draws one.
        let b = composed("\\```py\nx https://e.example/```\n||s||");
        assert!(code_of(&b).is_empty(), "{b:?}");
        assert_eq!(spoiled(&b), "s");
        let b = render_text(&ranged(
            "```py\nx https://e.example/```\ns",
            &[(31, 1, kourier_model::RangeKind::Spoiler)],
        ));
        assert_eq!(code_of(&b), [("py", "x https://e.example/")]);
    }

    // fence-closing-fence-trailing-tab-or-nbsp, through the composer.
    #[test]
    fn fence_closing_fence_trailing_tab_or_nbsp_composed() {
        for tail in ["\t", "\u{a0}"] {
            let b = composed(&format!("```\na\n```{tail}\n```\n\\```py\nx"));
            assert_eq!(
                code_of(&b),
                [("", format!("a\n```{tail}").as_str())],
                "{tail:?}"
            );
            let b = composed(&format!("\\```\nx\n\\`\\`\\`{tail}\n||s||"));
            assert!(code_of(&b).is_empty(), "{tail:?}: {b:?}");
            assert_eq!(spoiled(&b), "s", "{tail:?}");
        }
    }

    // Round 8.

    // writer-writer-spoiler-after-receiver-text-form-close-dropped: the Markdown of an edit,
    // sent again, shows on receipt what the original showed.
    #[test]
    fn writer_writer_spoiler_after_receiver_text_form_close_dropped() {
        use kourier_model::RangeKind::{Bold, Spoiler};
        use kourier_viewmodel::markdown_in::{Allow, parse, to_markdown};
        let body = "```\nnpm i```\npassword: hunter2";
        for ranges in [
            vec![(23, 7, Spoiler)],
            vec![(23, 7, Spoiler), (13, 8, Bold)],
        ] {
            let t = ranged(body, &ranges);
            let before = render_text(&t);
            assert_eq!(code_of(&before), [("", "npm i")]);
            assert_eq!(spoiled(&before), "hunter2");
            let md = to_markdown(&t, &kourier_viewmodel::NameMap::default(), Allow::ALL);
            let again = parse(&md, Allow::ALL).expect("a text");
            let after = render_text(&again);
            assert_eq!(code_of(&after), code_of(&before), "{md:?}");
            assert_eq!(all_text(&after), all_text(&before), "{md:?}");
            assert_eq!(spoiled(&after), "hunter2", "{md:?}");
            assert!(after == before, "{md:?}");
        }
    }

    // Round 8b.

    // writer-receiver-close-line-is-walk-opener-range-lost: a receiver closes its block on the
    // line where CommonMark opens one; the bold after it is text on receipt and stays.
    #[test]
    fn writer_receiver_close_line_is_walk_opener_range_lost() {
        use kourier_model::RangeKind::Bold;
        use kourier_viewmodel::markdown_in::{Allow, parse, to_markdown};
        for (body, at) in [
            ("- ```\n  a\n```\nb BB", 16),
            ("```\na```\n```\nb\n```\nc BB", 21),
            ("- ~~~\n  a\n~~~\nb BB", 16),
        ] {
            let t = ranged(body, &[(at, 2, Bold)]);
            let before = render_text(&t);
            assert!(seen(&before).iter().any(|s| matches!(s, Seen::Text(_, f)
                if f.iter().any(|f| f & BOLD != 0))));
            let md = to_markdown(&t, &kourier_viewmodel::NameMap::default(), Allow::ALL);
            let again = parse(&md, Allow::ALL).expect("a text");
            assert!(render_text(&again) == before, "{body:?} -> {md:?}");
        }
    }

    const HIDDEN: u8 = 1;
    const BOLD: u8 = 2;
    const LINKED: u8 = 4;

    /// A block as a receiver shows it: code as it is, text as its characters with their flags
    /// ([`HIDDEN`], [`BOLD`], [`LINKED`]).
    #[derive(PartialEq)]
    enum Seen {
        Code(String, String),
        Text(String, Vec<u8>),
    }

    fn seen(blocks: &[Block]) -> Vec<Seen> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Code { lang, code } => Some(Seen::Code(lang.clone(), code.clone())),
                Block::Text { spans, .. } => {
                    let mut text = String::new();
                    let mut flags = Vec::new();
                    for s in spans {
                        let f = [(s.spoiler, HIDDEN), (s.b, BOLD), (s.link.is_some(), LINKED)]
                            .into_iter()
                            .filter(|(on, _)| *on)
                            .fold(0, |f, (_, bit)| f | bit);
                        text.push_str(&s.text);
                        flags.extend(s.text.chars().map(|_| f));
                    }
                    Some(Seen::Text(text, flags))
                }
                _ => None,
            })
            .collect()
    }

    /// Typed lines of the shapes that matter to a receiver's blocks: fences, Text-form closes,
    /// list and quote fences, U+2028; `SS` is a spoiler, `BB` a bold, `LL` a link.
    const VIEW_LINES: &[&str] = &[
        "```",
        "````",
        "~~~",
        "```py",
        "a```",
        "a ```",
        "b~~~",
        "- ```",
        "  a```",
        "  ```",
        "> ```",
        "> a```",
        "1. ```",
        "   ```",
        "x",
        "p SS",
        "  q SS",
        "SS```",
        "- p SS",
        "",
        "\tk",
        "\tk SS",
        "a\u{2028}```",
        "```\u{2028}SS",
        "BB c",
        "  BB",
        "~~~ SS",
        "``` SS",
        "- a",
        "  - ```",
        "```  ",
        "SS",
        "-  BB SS",
        "```\t",
        "1) ```",
        "LL x",
        "  LL",
        "``` LL",
        "a\u{2028}b BB",
    ];

    const VIEW_CASES: usize = 8_000;

    /// The lines of `body` that stay indented code once every mark of the other lines is
    /// escaped (four columns in, after a blank line or none), where the writer cannot say a
    /// spoiler: its documented "cannot be said".
    fn bare_code_lines(body: &str) -> Vec<std::ops::Range<usize>> {
        let (mut out, mut at, mut para) = (Vec::new(), 0, false);
        for l in body.split('\n') {
            let mut col = 0;
            let blank = l.chars().all(|c| {
                match c {
                    ' ' => col += 1,
                    '\t' => col = col / 4 * 4 + 4,
                    _ => return false,
                }
                true
            });
            let code = !blank && col >= 4 && !para;
            para = !blank && !code;
            if code {
                out.push(at..at + l.len());
            }
            at += l.len() + 1;
        }
        out
    }

    /// Of the original's view `was` and the re-sent one's `now`: whether the blocks are the
    /// same, whether a character `was` hides is shown, and whether a bold or link is lost.
    fn compared(was: &[Seen], now: &[Seen]) -> (bool, bool, bool) {
        let same = was.len() == now.len()
            && was.iter().zip(now).all(|(a, b)| match (a, b) {
                (Seen::Text(a, _), Seen::Text(b, _)) => a == b,
                _ => a == b,
            });
        let (mut shown, mut gone) = (false, false);
        if same {
            for (a, b) in was.iter().zip(now) {
                if let (Seen::Text(_, fa), Seen::Text(_, fb)) = (a, b) {
                    for (fa, fb) in fa.iter().zip(fb) {
                        shown |= fa & HIDDEN != 0 && fb & HIDDEN == 0;
                        gone |= fa & (BOLD | LINKED) & !fb != 0;
                    }
                }
            }
        }
        (same, shown, gone)
    }

    /// The Markdown of a text, sent again, shows on receipt what the original showed:
    /// `to_markdown`, `parse`, `richtext::render` and [`text_blocks`] of the sent text against the
    /// original's, over generated texts of [`VIEW_LINES`] (a fixed seed, every kind allowed).
    /// (1) No character the original hides is shown after the re-send, but where the writer
    /// cannot say it (named, counted): `spoiler_on_a_bare_code_line`. (2) The blocks are the
    /// same. (3) The bolds and links lost are counted (none for these shapes).
    #[test]
    fn receiver_view_of_a_resent_text_property() {
        use kourier_model::{RangeKind, TextRange};
        use kourier_viewmodel::markdown_in::{Allow, parse, to_markdown};
        let mut x: u64 = 0x5eed_8b8b_0c3a_91d7;
        let mut next = |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        let start = std::time::Instant::now();
        let (mut cases, mut exact, mut lost) = (0usize, 0usize, 0usize);
        let mut left_out: std::collections::BTreeMap<&str, usize> = Default::default();
        let mut failed: Vec<String> = Vec::new();
        while cases < VIEW_CASES {
            let n = 2 + next(5);
            let body: Vec<&str> = (0..n).map(|_| VIEW_LINES[next(VIEW_LINES.len())]).collect();
            let body = body.join("\n");
            let mut ranges = Vec::new();
            for (tok, kind) in [
                ("SS", RangeKind::Spoiler),
                ("BB", RangeKind::Bold),
                ("LL", RangeKind::Link("https://e.example/".into())),
            ] {
                for (i, _) in body.match_indices(tok) {
                    ranges.push(TextRange {
                        start: i as u32,
                        len: 2,
                        kind: kind.clone(),
                    });
                }
            }
            if ranges.is_empty() {
                continue;
            }
            ranges.sort_by_key(|r| r.start);
            let t = kourier_model::Text { body, ranges };
            cases += 1;
            let md = to_markdown(&t, &kourier_viewmodel::NameMap::default(), Allow::ALL);
            let again = parse(&md, Allow::ALL).expect("a text");
            if again == t {
                exact += 1;
                continue;
            }
            let now = seen(&render_text(&again));
            let (mut same_blocks, mut shown, mut gone) = compared(&seen(&render_text(&t)), &now);
            if shown || !same_blocks {
                // Explained when the original without its spoilers on bare code lines shows
                // what the re-sent text shows.
                let code = bare_code_lines(&t.body);
                let on = |r: &TextRange| {
                    r.kind == RangeKind::Spoiler
                        && code.iter().any(|l| {
                            l.start < (r.start + r.len) as usize && (r.start as usize) < l.end
                        })
                };
                if t.ranges.iter().any(on) {
                    let mut said = t.clone();
                    said.ranges.retain(|r| !on(r));
                    let again = compared(&seen(&render_text(&said)), &now);
                    if again.0 && !again.1 {
                        *left_out.entry("spoiler_on_a_bare_code_line").or_default() += 1;
                        (same_blocks, shown, gone) = again;
                    }
                }
            }
            lost += usize::from(gone);
            if shown || !same_blocks || gone {
                failed.push(format!(
                    "{:?} {:?} -> {md:?}: hidden shown {shown}, same blocks {same_blocks}, \
                     range lost {gone}",
                    t.body,
                    t.ranges
                        .iter()
                        .map(|r| (r.start, r.len, &r.kind))
                        .collect::<Vec<_>>()
                ));
            }
        }
        failed.sort_by_key(|f| f.chars().count());
        eprintln!(
            "receiver view: {cases} texts, {exact} exact, {lost} with a bold or link lost, left \
             out {left_out:?}, {:?}",
            start.elapsed()
        );
        assert!(
            failed.is_empty(),
            "{} of {cases} differ on receipt; the smallest: {:#?}",
            failed.len(),
            &failed[..failed.len().min(12)]
        );
    }
}
