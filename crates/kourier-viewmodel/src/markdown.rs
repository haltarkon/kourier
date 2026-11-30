//! One message's text as a Markdown file ("Save as Markdown…", M2b; the chat export will call it per
//! message): the newest text with its formatting, nothing around it.
//!
//! What a run is (a style, a link, a mention, what is dropped, where a line ends) is the bubble's
//! own rule: `Runs::walk`, `richtext::mention_label`, `OpenBidi`. This file only decides how
//! it is spelled, and the input is hostile: every literal character is escaped on its own, so the
//! worst a failure can give is a stray `*` or a wrong style, never a link or HTML.
//!
//! The writer works line by line, in two passes: tokens, then the string. The rules, which no parser
//! in the program checks (`pulldown-cmark` reads the composer's Markdown in `markdown_in`, and is the oracle of the tests):
//!
//! - W1 Order. A link is outermost. Among `**`, `*`, `~~` and `||` the style that ends later is outer
//!   (tie: `||`, bold, italic, strike: a `||` beside a word needs no reference, a `**` does). Code
//!   is innermost.
//! - W2 No touching. A close and an open of bold or italic never share one `*` run, which is what a
//!   bold and an italic that cross or touch come to: the later style is dropped for the rest of its
//!   run, counted. Crossings with strike are written (`**abc~~de~~**~~fgh~~`).
//! - W3 Flanking, to a fixed point. A marker that fails its role under CommonMark 0.31 OR the older
//!   rule (a symbol or an emoji counts as neither letter nor punctuation, so it must pass both) gets
//!   the character beside it written as a reference (`**a.**&#98;`). What may be a symbol and is not
//!   known to be (Rust names no category S; a format character or a mark is no symbol to a reader)
//!   counts for neither side. A reference has punctuation on both sides, so it can break the marker
//!   on its other side: the pass repeats until nothing changes. The same judge holds for `~~`. If no
//!   character can fix it (the one written as a reference is a noncharacter, which a reader need not
//!   decode), the style is dropped, counted.
//! - W4 Nested after a merged opener. An opening `*` or `**` inside a style opened by a three-long
//!   `***` must be unable to close: the letter before it becomes a reference if the character after
//!   it is no punctuation (`***a**&#98;**c***`), else the inner style is dropped for the rest of its
//!   run, counted.
//! - W5 Code spaces. Code that starts and ends with a space, not all spaces, gets one more on each
//!   side: CommonMark strips one pair.
//! - W6 Empty. A run that writes nothing gets no markers.
//! - W7 Written. [`Written::lost_styles`] is added to at W2, W3 and W4 only.
//!
//! How the raw file reads, where it is a matter of taste and not of the reader, is `raw_form`.

use std::collections::HashMap;
use std::ops::Range;

use kourier_model::text::MENTION_PLACEHOLDER;
use kourier_model::{MessageId, RangeKind, Text, TextRange};

use crate::names::{Names, single_line};
use crate::preview::attachment_label;
use crate::richtext::{self, OpenBidi, Runs, Segment};
use crate::time::TimeContext;
use crate::timeline::{Block, MessageRow, RowKind};

/// What [`write`] gives.
#[derive(Clone, PartialEq, Eq)]
pub struct Written {
    /// The file: UTF-8 with no byte order mark, `\n` line ends, one final newline.
    pub text: String,
    /// How many runs of a style the writer could not write (W2, W3, W4).
    pub lost_styles: u32,
}

crate::safe_debug!(Written { lost_styles });

/// How the raw file reads, the one question of taste: what a viewer shows does not depend on it.
struct RawForm {
    /// Whether a character of the text gets a backslash.
    backslash: fn(char, &Place<'_>) -> bool,
    /// What ends a line inside a paragraph.
    line_break: &'static str,
}

/// THE CHOICE of [`RawForm`], and all of it. "As written": a backslash only where a character would
/// act, a line break inside a message as two spaces at the line's end. (Asked as one question;
/// another answer is one more function beside [`as_written`], the tests' table and a doc line.)
fn raw_form() -> RawForm {
    RawForm {
        backslash: as_written,
        line_break: "  \n",
    }
}

/// Whether `c` would act where it stands, and so gets a backslash. Anywhere: what opens something.
/// `]` only in a link's text, because `[` is always escaped. `_` only unless letters or digits stand
/// on both sides in the source. At a line's start, by CommonMark's own conditions (so `10.30 x`,
/// `+380`, `#тег`, `1.5 x` and `-5` read and grep as written). Outside a link, the `:` of `http://`
/// and the `.` of `www.`: a viewer that links bare addresses must not link what the bubble refused.
fn as_written(c: char, place: &Place<'_>) -> bool {
    match c {
        // `$` too: GitHub reads `$…$` as math, and `\$` is a literal `$` everywhere.
        '\\' | '*' | '`' | '~' | '[' | '<' | '|' | '$' => true,
        '&' => place.opens_reference(),
        ']' => place.in_link(),
        '_' => !place.between_letters(),
        '!' => place.before_link(),
        ':' => place.ends_scheme(),
        '>' => place.starts_line(),
        '#' => place.starts_line() && place.is_heading_mark(),
        '+' => place.starts_line() && place.blank_after(),
        '-' => place.starts_line() && (place.blank_after() || place.alone_on_line()),
        '=' => place.starts_line() && place.alone_on_line(),
        ')' => place.ends_list_number(),
        '.' => place.ends_list_number() || place.ends_www(),
        _ => false,
    }
}

const BOLD: u8 = 1;
const ITALIC: u8 = 1 << 1;
const STRIKE: u8 = 1 << 2;
const SPOILER: u8 = 1 << 3;
const MONO: u8 = 1 << 4;
/// The styles a `*` run writes.
const STARS: u8 = BOLD | ITALIC;
/// W1's tie, first outermost.
const TIE: [u8; 4] = [SPOILER, BOLD, ITALIC, STRIKE];

fn marker(style: u8) -> &'static str {
    match style {
        BOLD => "**",
        ITALIC => "*",
        STRIKE => "~~",
        _ => "||",
    }
}

/// The character a style's marker is made of.
fn marker_char(style: u8) -> char {
    match style {
        BOLD | ITALIC => '*',
        STRIKE => '~',
        _ => '|',
    }
}

fn style_bits(seg: &Segment<'_>) -> u8 {
    let s = seg.style;
    [
        (s.bold, BOLD),
        (s.italic, ITALIC),
        (s.strike, STRIKE),
        (s.spoiler, SPOILER),
        (s.mono, MONO),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// One character the file holds, with what lies on it.
#[derive(Clone, Copy)]
struct Cell {
    ch: char,
    styles: u8,
    /// One more than the index of its link in the list of links; 0: none.
    link: u32,
}

/// A link the file writes.
struct Link<'a> {
    href: &'a str,
    /// One the text holds by itself, not a link range.
    found: bool,
}

/// In the file only http and https are links; whatever else the bubble takes stays text (a click in
/// a viewer has no "Open Link?" dialog).
fn is_web(href: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        href.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })
}

/// Whether what follows an `&` could make it a reference: `#`, letters and digits, then `;`.
fn reference_follows(rest: impl Iterator<Item = char>) -> bool {
    let mut any = false;
    for c in rest {
        match c {
            ';' => return any,
            '#' => any = true,
            c if c.is_ascii_alphanumeric() => any = true,
            _ => return false,
        }
    }
    false
}

/// The address between `<` and `>` of a link's destination.
fn destination(href: &str) -> String {
    let mut out = String::with_capacity(href.len() + 8);
    for c in href.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("\\<"),
            '>' => out.push_str("\\>"),
            '&' => out.push_str("&amp;"),
            c => out.push(c),
        }
    }
    out
}

/// Whether `href` may be written as `<href>`: autolinks and destinations read these differently.
fn fits_autolink(href: &str) -> bool {
    !href.contains(['<', '>', '\\'])
        && !href
            .char_indices()
            .any(|(i, c)| c == '&' && reference_follows(href[i + 1..].chars()))
}

/// What the file does not hold, as the bubble does not draw it: a control and a lone placeholder (a
/// mention's stands for its label, and never gets here).
fn is_dropped(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t')) || c == MENTION_PLACEHOLDER
}

/// The text of `text` as a Markdown file.
pub fn write(text: &Text, names: &dyn Names) -> Written {
    write_with(text, names, true)
}

/// [`write`], where `find_links` says whether an address in the text that the bubble would link is
/// written as a link. A name, a quote, a file name or a notice is written with `false`: what is not
/// a message's own text stays literal (an address in it is escaped, never a link).
fn write_with(text: &Text, names: &dyn Names, find_links: bool) -> Written {
    let found = if find_links {
        richtext::find_urls(&text.body)
    } else {
        Vec::new()
    };
    let runs = Runs::new(text, found);
    let mut cells: Vec<Cell> = Vec::with_capacity(text.body.len());
    let mut ends: Vec<usize> = Vec::new();
    let mut links: Vec<Link<'_>> = Vec::new();
    runs.walk(&mut |seg| {
        // A run of dropped characters is not there: its link cuts no other link.
        if seg.mention.is_none() && text.body[seg.start..seg.end].chars().all(is_dropped) {
            return;
        }
        let styles = style_bits(seg);
        let link = match seg.link {
            Some(href) if is_web(href) => {
                let same = links
                    .last()
                    .is_some_and(|l| l.href == href && l.found == seg.link_found);
                if !same {
                    links.push(Link {
                        href,
                        found: seg.link_found,
                    });
                }
                links.len() as u32
            }
            _ => 0,
        };
        let mut push = |ch: char| match ch {
            '\n' | '\u{2028}' | '\u{2029}' => ends.push(cells.len()),
            c if is_dropped(c) => {}
            _ => cells.push(Cell { ch, styles, link }),
        };
        match seg.mention {
            Some(kind) => {
                push('@');
                richtext::mention_label(kind, names).chars().for_each(push);
            }
            None => text.body[seg.start..seg.end].chars().for_each(push),
        }
    });
    ends.push(cells.len());

    let mut lines: Vec<Range<usize>> = Vec::with_capacity(ends.len());
    let mut from = 0;
    for end in ends {
        lines.push(from..end);
        from = end;
    }
    // Dropped characters can leave empty lines at the end, where the bubble's trim did not see them.
    while lines.last().is_some_and(Range::is_empty) {
        lines.pop();
    }
    for line in &lines {
        no_link_over_spaces(&mut cells[line.clone()]);
    }
    quiet_bidi_before_links(&mut cells, &lines);
    if !find_links {
        close_bidi_at_line_ends(&mut cells, &lines);
    }

    let raw = raw_form();
    let mut out = String::with_capacity(text.body.len() + text.body.len() / 8 + 1);
    let mut lost_styles = 0;
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            out.push('\n');
            continue;
        }
        let file_start = out.is_empty();
        lost_styles += write_line(&mut cells[line.clone()], &links, &raw, file_start, &mut out);
        let more = lines.get(i + 1).is_some_and(|next| !next.is_empty());
        out.push_str(if more { raw.line_break } else { "\n" });
    }
    if out.is_empty() {
        out.push('\n');
    }
    Written {
        text: out,
        lost_styles,
    }
}

/// The run of cells from `at` on that have its link.
fn link_run(cells: &[Cell], at: usize) -> Range<usize> {
    let link = cells[at].link;
    let mut end = at;
    while end < cells.len() && cells[end].link == link {
        end += 1;
    }
    at..end
}

/// A link over only spaces writes nothing (each line of a link is its own link).
fn no_link_over_spaces(cells: &mut [Cell]) {
    let mut i = 0;
    while i < cells.len() {
        let run = link_run(cells, i);
        i = run.end;
        if cells[run.clone()].iter().all(|c| c.ch.is_whitespace()) {
            for cell in &mut cells[run] {
                cell.link = 0;
            }
        }
    }
}

/// A bidi control still open where a link starts becomes U+2060, as in the bubble ([`OpenBidi`]); so
/// does one opened inside the link and still open where it ends (RA-2). The bubble never draws the
/// address after the link's text, but the file is read raw: `](<address>)` stands right after the
/// text, and an override opened in the text would reorder it.
fn quiet_bidi_before_links(cells: &mut [Cell], lines: &[Range<usize>]) {
    let mut open = OpenBidi::default();
    for line in lines {
        let mut link = 0;
        for i in line.clone() {
            let here = cells[i].link;
            if here != link {
                for at in open.close_all() {
                    cells[at].ch = '\u{2060}';
                }
            }
            link = here;
            open.track(cells[i].ch, i);
        }
        if link != 0 {
            for at in open.close_all() {
                cells[at].ch = '\u{2060}';
            }
        }
    }
}

/// M3: a name, a quote's author, a file name or a notice stands on a line that goes on (the clock, the
/// quoted words): every bidi control still open where its line ends becomes U+2060, as RA-2 does where
/// a link ends, so it cannot reorder what follows it.
fn close_bidi_at_line_ends(cells: &mut [Cell], lines: &[Range<usize>]) {
    for line in lines {
        let mut open = OpenBidi::default();
        for i in line.clone() {
            open.track(cells[i].ch, i);
        }
        for at in open.close_all() {
            cells[at].ch = '\u{2060}';
        }
    }
}

/// Spaces at a run's edge go outside its markers, and a run of only spaces gets none. A link cuts a
/// run: a space beside its `[` or `)` is at the edge of a piece. "Space" is Unicode's Zs and the tab.
fn move_spaces_out(cells: &mut [Cell]) {
    for style in [BOLD, ITALIC, STRIKE, SPOILER, MONO] {
        let mut i = 0;
        while i < cells.len() {
            if cells[i].styles & style == 0 {
                i += 1;
                continue;
            }
            let link = cells[i].link;
            let mut end = i;
            while end < cells.len() && cells[end].styles & style != 0 && cells[end].link == link {
                end += 1;
            }
            let (mut a, mut b) = (i, end);
            while a < b && cells[a].ch.is_whitespace() {
                cells[a].styles &= !style;
                a += 1;
            }
            while b > a && cells[b - 1].ch.is_whitespace() {
                cells[b - 1].styles &= !style;
                b -= 1;
            }
            i = end;
        }
    }
}

/// A style the writer gives up (W2, W3, W4).
struct Dropped {
    style: u8,
    /// A cell of the run.
    at: usize,
    /// All of the run, not only from `at` on.
    whole: bool,
}

fn drop_style(cells: &mut [Cell], dropped: &Dropped) {
    let Dropped { style, at, whole } = *dropped;
    let link = cells[at].link;
    let goes_on = |cell: &Cell| cell.styles & style != 0 && cell.link == link;
    let mut i = at;
    while i < cells.len() && goes_on(&cells[i]) {
        cells[i].styles &= !style;
        i += 1;
    }
    let mut i = at;
    while whole && i > 0 && goes_on(&cells[i - 1]) {
        cells[i - 1].styles &= !style;
        i -= 1;
    }
}

/// How a character of the text stands in the source. (The backslash is decided in pass two; it
/// changes no class: only ASCII punctuation gets one.)
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Plain,
    Reference,
}

enum Token {
    /// A character of the text; `at` is its cell.
    Char {
        at: usize,
        form: Form,
    },
    /// A style's marker; `at` is a cell of the run it opens or closes.
    Mark {
        style: u8,
        open: bool,
        at: usize,
    },
    /// Code with its backticks.
    Code(String),
    LinkOpen,
    /// `](<…>)` of this link.
    LinkClose(u32),
    /// `<…>` of this link.
    Auto(u32),
}

impl Token {
    /// The first character it has in the source.
    fn first_in_source(&self, cells: &[Cell]) -> char {
        match self {
            Token::Char {
                at,
                form: Form::Plain,
            } => cells[*at].ch,
            Token::Char { .. } => '&',
            Token::Mark { style, .. } => marker_char(*style),
            Token::Code(_) => '`',
            Token::LinkOpen => '[',
            Token::LinkClose(_) => ']',
            Token::Auto(_) => '<',
        }
    }

    /// The last character it has in the source.
    fn last_in_source(&self, cells: &[Cell]) -> char {
        match self {
            Token::Char {
                at,
                form: Form::Plain,
            } => cells[*at].ch,
            Token::Char { .. } => ';',
            Token::Mark { style, .. } => marker_char(*style),
            Token::Code(_) => '`',
            Token::LinkOpen => '[',
            Token::LinkClose(_) => ')',
            Token::Auto(_) => '>',
        }
    }
}

/// W1 and W2 at the cell `i`: closes what no longer lies on it and opens what newly does.
fn marks_at(
    cells: &mut [Cell],
    i: usize,
    open: &mut Vec<u8>,
    toks: &mut Vec<Token>,
    lost: &mut u32,
) {
    loop {
        let here = cells[i].styles;
        let mut want: Vec<u8> = open
            .iter()
            .copied()
            .filter(|style| here & style != 0)
            .collect();
        // W1: what opens here, the style that ends later first.
        let mut new: Vec<(usize, usize, u8)> = TIE
            .iter()
            .enumerate()
            .filter(|(_, style)| here & **style != 0 && !open.contains(style))
            .map(|(order, style)| {
                let link = cells[i].link;
                let end = cells[i..]
                    .iter()
                    .take_while(|c| c.styles & style != 0 && c.link == link)
                    .count();
                (usize::MAX - end, order, *style)
            })
            .collect();
        new.sort_unstable();
        want.extend(new.iter().map(|(_, _, style)| *style));

        let keep = open.iter().zip(&want).take_while(|(o, w)| o == w).count();
        // W2: the last that closes and the first that opens would share a `*` run: a bold and an
        // italic that cross come to this, unless a strike or a spoiler stands between them.
        if let (Some(closes), Some(opens)) = (open.get(keep), want.get(keep))
            && closes & STARS != 0
            && opens & STARS != 0
        {
            for &style in want[keep..].iter().take_while(|style| *style & STARS != 0) {
                drop_style(
                    cells,
                    &Dropped {
                        style,
                        at: i,
                        whole: false,
                    },
                );
                *lost += 1;
            }
            continue;
        }
        close_marks(open, keep, i, toks);
        for &style in &want[keep..] {
            open.push(style);
            toks.push(Token::Mark {
                style,
                open: true,
                at: i,
            });
        }
        return;
    }
}

/// Closes the open marks down to `keep` of them; the cell before `i` was the last under them.
fn close_marks(open: &mut Vec<u8>, keep: usize, i: usize, toks: &mut Vec<Token>) {
    while open.len() > keep {
        if let Some(style) = open.pop() {
            toks.push(Token::Mark {
                style,
                open: false,
                at: i.saturating_sub(1),
            });
        }
    }
}

/// Code with its backticks: a run one longer than the longest inside, padded by a space when the
/// content has a backtick at an edge (else it would join the run) or a space at both (W5).
fn code(cells: &[Cell]) -> String {
    let content: String = cells.iter().map(|c| c.ch).collect();
    let mut longest = 0;
    let mut run = 0;
    for c in content.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let spaces_at_both =
        content.starts_with(' ') && content.ends_with(' ') && !content.trim_matches(' ').is_empty();
    let pad = if content.starts_with('`') || content.ends_with('`') || spaces_at_both {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{content}{pad}{fence}")
}

/// Where a link the text holds by itself ends when it can be written as `<url>`: it has its scheme
/// (the text is the address) and no style lies on it.
fn autolink_end(cells: &[Cell], i: usize, link: &Link<'_>) -> Option<usize> {
    if !link.found || !fits_autolink(link.href) {
        return None;
    }
    let run = link_run(cells, i);
    let spelled = cells[run.clone()]
        .iter()
        .map(|c| c.ch)
        .eq(link.href.chars());
    let plain = cells[run.clone()].iter().all(|c| c.styles == 0);
    (spelled && plain).then_some(run.end)
}

/// Pass one: the line as tokens (W1, W2, W5). A dropped style leaves `cells` without it.
fn tokens(cells: &mut [Cell], links: &[Link<'_>], lost: &mut u32) -> Vec<Token> {
    let mut toks = Vec::with_capacity(cells.len() + 8);
    let mut open: Vec<u8> = Vec::with_capacity(4);
    let mut link = 0;
    let mut i = 0;
    while i < cells.len() {
        if cells[i].link != link {
            close_marks(&mut open, 0, i, &mut toks);
            if link != 0 {
                toks.push(Token::LinkClose(link));
            }
            link = cells[i].link;
            if link != 0 {
                if let Some(end) = autolink_end(cells, i, &links[link as usize - 1]) {
                    toks.push(Token::Auto(link));
                    link = 0;
                    i = end;
                    continue;
                }
                toks.push(Token::LinkOpen);
            }
        }
        marks_at(cells, i, &mut open, &mut toks, lost);
        let styles = cells[i].styles;
        let mut end = i + 1;
        while end < cells.len() && cells[end].styles == styles && cells[end].link == link {
            end += 1;
        }
        if styles & MONO != 0 {
            toks.push(Token::Code(code(&cells[i..end])));
        } else {
            toks.extend((i..end).map(|at| Token::Char {
                at,
                form: Form::Plain,
            }));
        }
        i = end;
    }
    close_marks(&mut open, 0, cells.len(), &mut toks);
    if link != 0 {
        toks.push(Token::LinkClose(link));
    }
    toks
}

/// The white space a line starts and ends with is written as references: a reference never counts
/// as indentation and is not stripped at a line's end (some readers trim every Unicode space there,
/// so all of them). A U+FEFF at the very start of the file too: a reader would take it for a byte
/// order mark.
fn references_at_the_edges(toks: &mut [Token], cells: &[Cell], file_start: bool) {
    let mark = |tok: &mut Token| match tok {
        Token::Char { at, form } if cells[*at].ch.is_whitespace() => {
            *form = Form::Reference;
            true
        }
        _ => false,
    };
    for tok in toks.iter_mut() {
        if !mark(tok) {
            break;
        }
    }
    for tok in toks.iter_mut().rev() {
        if !mark(tok) {
            break;
        }
    }
    if file_start
        && let Some(Token::Char { at, form }) = toks.first_mut()
        && cells[*at].ch == '\u{FEFF}'
    {
        *form = Form::Reference;
    }
}

/// Unicode's letters that are symbols to CommonMark: `char::is_alphanumeric` names them because they
/// have Other_Alphabetic, and their category is So.
fn is_circled_letter(c: char) -> bool {
    matches!(u32::from(c),
        0x24B6..=0x24E9 | 0x1F130..=0x1F149 | 0x1F150..=0x1F169 | 0x1F170..=0x1F189)
}

/// What is surely a symbol, category S: the circled letters, and the blocks of emoji that are all S
/// (Misc Symbols, Pictographs, Emoticons, the assigned part of Transport, Supplemental Symbols).
fn is_known_symbol(c: char) -> bool {
    is_circled_letter(c)
        || matches!(u32::from(c),
            0x2600..=0x26FF | 0x1F300..=0x1F64F | 0x1F680..=0x1F6C5 | 0x1F900..=0x1F9FF)
}

/// Whether a reader may take `c` for punctuation: CommonMark 0.31 (`symbols`: categories P and S) or
/// the older rule (category P). Rust names no category S, so everything that is neither space, letter,
/// digit nor P may be a symbol here.
fn may_be_punct(c: char, symbols: bool) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    richtext::is_punctuation(c)
        || (symbols && !c.is_whitespace() && (!c.is_alphanumeric() || is_known_symbol(c)))
}

/// Whether a reader surely takes `c` for punctuation. What may be a symbol and is not known to be
/// (a format character or a mark is neither letter nor symbol's kin to Rust, and a letter to a reader)
/// counts for nothing on the side where punctuation would help: at worst one needless reference.
fn surely_punct(c: char, symbols: bool) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    richtext::is_punctuation(c) || (symbols && is_known_symbol(c))
}

/// CommonMark's "can open", under both rules and whatever the character beside it turns out to be.
fn can_open(prev: char, next: char) -> bool {
    !next.is_whitespace()
        && [true, false].iter().all(|&symbols| {
            !may_be_punct(next, symbols) || prev.is_whitespace() || surely_punct(prev, symbols)
        })
}

/// CommonMark's "can close", under both rules and whatever the character beside it turns out to be.
fn can_close(prev: char, next: char) -> bool {
    !prev.is_whitespace()
        && [true, false].iter().all(|&symbols| {
            !may_be_punct(prev, symbols) || next.is_whitespace() || surely_punct(next, symbols)
        })
}

/// Whether some reader could close here (W4 must rule that out).
fn might_close(prev: char, next: char) -> bool {
    !prev.is_whitespace()
        && [true, false].iter().any(|&symbols| {
            !surely_punct(prev, symbols) || next.is_whitespace() || may_be_punct(next, symbols)
        })
}

/// A character a reader need not decode from a reference (markdown-it does not).
fn is_noncharacter(c: char) -> bool {
    let c = u32::from(c);
    c & 0xFFFE == 0xFFFE || (0xFDD0..=0xFDEF).contains(&c)
}

/// The last token of the run of markers of one character that starts at `x`.
fn run_last(toks: &[Token], x: usize) -> usize {
    let family = |tok: &Token| match tok {
        Token::Mark { style, .. } => Some(if style & STARS != 0 { STARS } else { *style }),
        _ => None,
    };
    let mut y = x;
    while toks
        .get(y + 1)
        .is_some_and(|t| family(t) == family(&toks[x]))
    {
        y += 1;
    }
    y
}

/// The character before and the one after the tokens `x..=y` in the source; a line's edge is white
/// space.
fn around(toks: &[Token], cells: &[Cell], x: usize, y: usize) -> (char, char) {
    let prev = x
        .checked_sub(1)
        .map_or(' ', |p| toks[p].last_in_source(cells));
    let next = toks.get(y + 1).map_or(' ', |t| t.first_in_source(cells));
    (prev, next)
}

/// Writes the character token `at` as a reference, if it is one and can be.
fn make_reference(toks: &mut [Token], cells: &[Cell], at: Option<usize>) -> bool {
    match at.and_then(|at| toks.get_mut(at)) {
        Some(Token::Char {
            at,
            form: form @ Form::Plain,
        }) if !is_noncharacter(cells[*at].ch) => {
            *form = Form::Reference;
            true
        }
        _ => false,
    }
}

/// One pass of W3. Answers whether a character became a reference.
fn flanking(toks: &mut [Token], cells: &[Cell], dropped: &mut Vec<Dropped>) -> bool {
    let mut changed = false;
    let mut x = 0;
    while x < toks.len() {
        let Token::Mark { style, open, at } = toks[x] else {
            x += 1;
            continue;
        };
        let y = run_last(toks, x);
        let (prev, next) = around(toks, cells, x, y);
        let ok = style == SPOILER
            || if open {
                can_open(prev, next)
            } else {
                can_close(prev, next)
            };
        if !ok {
            let target = match (open, prev.is_whitespace(), next.is_whitespace()) {
                (true, _, true) | (false, false, _) => Some(y + 1),
                _ => x.checked_sub(1),
            };
            if make_reference(toks, cells, target) {
                changed = true;
            } else {
                dropped.push(Dropped {
                    style,
                    at,
                    whole: true,
                });
            }
        }
        x = y + 1;
    }
    changed
}

/// One pass of W4. Answers whether a character became a reference.
fn nested(toks: &mut [Token], cells: &[Cell], dropped: &mut Vec<Dropped>) -> bool {
    let mut changed = false;
    // What is open: each style and how long the `*` run was that opened it.
    let mut open_runs: Vec<(u8, usize)> = Vec::with_capacity(2);
    let mut x = 0;
    while x < toks.len() {
        let Token::Mark { style, open, at } = toks[x] else {
            x += 1;
            continue;
        };
        if style & STARS == 0 {
            x += 1;
            continue;
        }
        let y = run_last(toks, x);
        let marks: Vec<u8> = toks[x..=y]
            .iter()
            .filter_map(|t| match t {
                Token::Mark { style, .. } => Some(*style),
                _ => None,
            })
            .collect();
        if open {
            let long: usize = marks.iter().map(|s| marker(*s).len()).sum();
            let (prev, next) = around(toks, cells, x, y);
            let trapped = long < 3
                && open_runs.iter().any(|(_, opened)| *opened == 3)
                && might_close(prev, next);
            if trapped {
                let letter = !prev.is_whitespace() && !may_be_punct(prev, true);
                if letter
                    && !may_be_punct(next, true)
                    && make_reference(toks, cells, x.checked_sub(1))
                {
                    changed = true;
                } else {
                    dropped.push(Dropped {
                        style,
                        at,
                        whole: false,
                    });
                    x = y + 1;
                    continue;
                }
            }
            open_runs.extend(marks.iter().map(|s| (*s, long)));
        } else {
            for s in marks {
                if let Some(i) = open_runs.iter().rposition(|(open, _)| *open == s) {
                    open_runs.remove(i);
                }
            }
        }
        x = y + 1;
    }
    changed
}

/// W3 and W4 to a fixed point. What it answers must be dropped before the line is written.
fn settle(toks: &mut [Token], cells: &[Cell]) -> Vec<Dropped> {
    let mut dropped = Vec::new();
    loop {
        let mut changed = flanking(toks, cells, &mut dropped);
        changed |= nested(toks, cells, &mut dropped);
        if !dropped.is_empty() || !changed {
            return dropped;
        }
    }
}

/// Where a character token stands, for [`RawForm::backslash`]: judged in the source, in pass two.
struct Place<'t> {
    toks: &'t [Token],
    cells: &'t [Cell],
    /// Its token.
    at: usize,
    /// The first token after the references that start the line.
    first: usize,
}

impl Place<'_> {
    /// The text's character at the token `i`, however it is written.
    fn char_at(&self, i: usize) -> Option<char> {
        match self.toks.get(i) {
            Some(Token::Char { at, .. }) => Some(self.cells[*at].ch),
            _ => None,
        }
    }

    /// The character at the token `i` when it stands in the source as itself.
    fn plain_at(&self, i: usize) -> Option<char> {
        match self.toks.get(i) {
            Some(Token::Char {
                at,
                form: Form::Plain,
            }) => Some(self.cells[*at].ch),
            _ => None,
        }
    }

    fn in_link(&self) -> bool {
        matches!(self.toks.get(self.at), Some(Token::Char { at, .. }) if self.cells[*at].link != 0)
    }

    fn opens_reference(&self) -> bool {
        reference_follows((self.at + 1..).map_while(|i| self.plain_at(i)))
    }

    fn between_letters(&self) -> bool {
        let (prev, next) = around(self.toks, self.cells, self.at, self.at);
        // The same two rule sets as W3: a circled or squared letter is Alphabetic to Rust but a
        // symbol (punctuation) to CommonMark 0.31, so a `_` beside one may open or close there.
        let letter = |c: char| c.is_alphanumeric() && !may_be_punct(c, true);
        letter(prev) && letter(next)
    }

    /// `!` before a link's `[` would make the link a picture.
    fn before_link(&self) -> bool {
        matches!(self.toks.get(self.at + 1), Some(Token::LinkOpen))
    }

    /// Whether the characters right before this one spell `word`, in any case.
    fn spelled_before(&self, word: &str) -> bool {
        self.at >= word.len()
            && word.chars().enumerate().all(|(i, c)| {
                self.char_at(self.at - word.len() + i)
                    .is_some_and(|here| here.eq_ignore_ascii_case(&c))
            })
    }

    fn ends_scheme(&self) -> bool {
        !self.in_link()
            && self.char_at(self.at + 1) == Some('/')
            && self.char_at(self.at + 2) == Some('/')
            && ["http", "https", "ftp"]
                .iter()
                .any(|s| self.spelled_before(s))
    }

    fn ends_www(&self) -> bool {
        !self.in_link() && self.spelled_before("www")
    }

    fn starts_line(&self) -> bool {
        self.at == self.first
    }

    /// Whether the token `i` is a space, a tab or the line's end.
    fn blank_at(&self, i: usize) -> bool {
        i >= self.toks.len() || matches!(self.plain_at(i), Some(' ' | '\t'))
    }

    fn blank_after(&self) -> bool {
        self.blank_at(self.at + 1)
    }

    /// One to six `#` from here, then a space, a tab or the line's end.
    fn is_heading_mark(&self) -> bool {
        let n = (self.at..)
            .take_while(|i| self.plain_at(*i) == Some('#'))
            .count();
        n <= 6 && self.blank_at(self.at + n)
    }

    /// Nothing but this character and spaces on the rest of the line.
    fn alone_on_line(&self) -> bool {
        let me = self.char_at(self.at);
        (self.at + 1..self.toks.len()).all(|i| {
            let c = self.char_at(i);
            c == me || matches!(c, Some(' ' | '\t'))
        })
    }

    /// The `.` or `)` after the one to nine digits that start the line, then a space, a tab or the
    /// line's end.
    fn ends_list_number(&self) -> bool {
        let digits = self.at.saturating_sub(self.first);
        (1..=9).contains(&digits)
            && (self.first..self.at).all(|i| self.plain_at(i).is_some_and(|c| c.is_ascii_digit()))
            && self.blank_after()
    }
}

/// Pass two: one line, into `out`. Answers how many styles it lost.
fn write_line(
    cells: &mut [Cell],
    links: &[Link<'_>],
    raw: &RawForm,
    file_start: bool,
    out: &mut String,
) -> u32 {
    move_spaces_out(cells);
    let mut lost = 0;
    let toks = loop {
        let mut toks = tokens(cells, links, &mut lost);
        references_at_the_edges(&mut toks, cells, file_start);
        let dropped = settle(&mut toks, cells);
        if dropped.is_empty() {
            break toks;
        }
        lost += dropped.len() as u32;
        for d in &dropped {
            drop_style(cells, d);
        }
    };
    let first = toks
        .iter()
        .take_while(|t| {
            matches!(t, Token::Char { at, form: Form::Reference } if cells[*at].ch.is_whitespace())
        })
        .count();
    for (at, tok) in toks.iter().enumerate() {
        match tok {
            Token::Char {
                at: cell,
                form: Form::Plain,
            } => {
                let ch = cells[*cell].ch;
                let place = Place {
                    toks: &toks,
                    cells,
                    at,
                    first,
                };
                if (raw.backslash)(ch, &place) {
                    out.push('\\');
                }
                out.push(ch);
            }
            Token::Char { at: cell, .. } => {
                out.push_str("&#");
                out.push_str(&u32::from(cells[*cell].ch).to_string());
                out.push(';');
            }
            Token::Mark { style, .. } => out.push_str(marker(*style)),
            Token::Code(code) => out.push_str(code),
            Token::LinkOpen => out.push('['),
            Token::LinkClose(link) => {
                out.push_str("](<");
                out.push_str(&destination(links[*link as usize - 1].href));
                out.push_str(">)");
            }
            Token::Auto(link) => {
                out.push('<');
                out.push_str(links[*link as usize - 1].href);
                out.push('>');
            }
        }
    }
    lost
}

/// One line (or the lines of one message text) of the file: [`write`] without its final newline.
fn line_of(text: &Text, names: &dyn Names) -> (String, u32) {
    line_with(text, names, false)
}

/// [`line_of`] for a message's own text, where an address is a link as in the one-message file.
fn line_with(text: &Text, names: &dyn Names, find_links: bool) -> (String, u32) {
    let w = write_with(text, names, find_links);
    (w.text.trim_end_matches('\n').to_owned(), w.lost_styles)
}

/// `lead` in `style`, then `", "` and `tail` (when `tail` is not empty), as one written line:
/// the writer escapes and spaces the markers, so a hostile `lead` can only lose its style.
fn styled_line(lead: &str, style: RangeKind, tail: &str, names: &dyn Names) -> (String, u32) {
    let mut body = lead.to_owned();
    let mut ranges = Vec::new();
    if !lead.is_empty() {
        ranges.push(TextRange {
            start: 0,
            len: lead.len() as u32,
            kind: style,
        });
    }
    if !tail.is_empty() {
        if !lead.is_empty() {
            body.push_str(", ");
        }
        body.push_str(tail);
    }
    line_of(&Text { body, ranges }, names)
}

/// What the file says about a selected message besides (or instead of) its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// A view-once message (H1): its caption never reaches the file; one italic line says what it is.
    ViewOnce,
    /// The rest of a long text has not been joined yet (L7): the text written is the cut one, and
    /// one italic line says so.
    Unjoined,
}

/// The selected messages of a chat as one Markdown file ("Save as Markdown…" of the selection
/// bar). `rows` are the rows the timeline builds, newest first, as [`crate::selection::copy_text`]
/// takes them, and the file is oldest first; date headers, the unread marker and the loading row
/// add nothing. `texts` holds the core's text of each message (with its ranges), so a message's
/// text is written exactly as the one-message file writes it; a message without an entry is
/// written from its shown plain text. `notes` says what else the file tells of a message ([`Note`]).
///
/// ```text
/// ## 13 October 2026            a date line before the first message and at every local day change,
///                              always absolute
/// ### **Ari**, 18:30           the header: a level-3 heading of the shown name in bold and the local
///                              clock (review R-M2 M5: a text can never make a heading, so no
///                              message can hold a line that reads as another person's header)
/// > Ari: We fly at seven       only for a reply: the quote, then an empty line
/// We fly at **seven**          the text, the whole of a long one
/// \[IMG.jpg\]                  one line per file or picture
///                              an empty line between messages
/// ```
///
/// A notice or a call (no sender) is `### *its text*, 18:30`; a deleted message or a placeholder is
/// the header and its text in italics. The line a text, a name or a file name could fall into is
/// written by [`write`], so no link, picture or HTML appears that the writer did not write.
/// `lost_styles` sums over the lines. Nothing to write gives an empty [`Written::text`].
pub fn write_selection(
    rows: &[MessageRow],
    texts: &HashMap<MessageId, &Text>,
    notes: &HashMap<MessageId, Note>,
    names: &dyn Names,
    time: &TimeContext<'_>,
) -> Written {
    let mut out = String::new();
    let mut lost = 0u32;
    let mut day: Option<i64> = None;
    let add = |(line, n): (String, u32), lost: &mut u32| {
        *lost += n;
        line
    };
    for row in rows.iter().rev() {
        if !matches!(row.kind, RowKind::Message | RowKind::System) {
            continue;
        }
        let this_day = time.day_number(row.sent_at);
        if day != Some(this_day) {
            day = Some(this_day);
            let date = add(
                line_of(&Text::plain(time.full_date(row.sent_at)), names),
                &mut lost,
            );
            out.push_str("## ");
            out.push_str(&date);
            out.push_str("\n\n");
        }
        let clock = time.clock(row.sent_at);
        // The paragraphs after the header: (text, is a quote).
        let mut parts: Vec<(String, bool)> = Vec::new();
        let note = row.message_id().and_then(|id| notes.get(&id)).copied();
        // The header is a heading (`### `): `write` escapes a `#` at a line's start in every text, so
        // only the writer makes one (review R-M2 M5, his answer "### heading").
        out.push_str("### ");
        if row.kind == RowKind::System {
            let text = single_line(&row.text);
            out.push_str(&add(
                styled_line(&text, RangeKind::Italic, &clock, names),
                &mut lost,
            ));
        } else {
            let name = single_line(&row.author);
            out.push_str(&add(
                styled_line(&name, RangeKind::Bold, &clock, names),
                &mut lost,
            ));
            if note == Some(Note::ViewOnce) {
                let word = crate::i18n::trc("@info:preview kind of message", "View-once media");
                let line = add(
                    styled_line(&single_line(&word), RangeKind::Italic, "", names),
                    &mut lost,
                );
                parts.push((line, false));
            }
            for block in &row.blocks {
                match block {
                    // A view-once message stays out of the file but for its header and the placeholder
                    // line: no caption, no file name, no quote (Copy as Text leaves it out whole).
                    _ if note == Some(Note::ViewOnce) => {}
                    Block::Quote(q) => {
                        let who = single_line(&q.author);
                        let said = single_line(&q.text);
                        let one = match (who.is_empty(), said.is_empty()) {
                            (false, false) => format!("{who}: {said}"),
                            (false, true) => who,
                            _ => said,
                        };
                        if !one.is_empty() {
                            let line = add(line_of(&Text::plain(one), names), &mut lost);
                            parts.push((format!("> {line}"), true));
                        }
                    }
                    Block::Text(t) => {
                        let line = match row.message_id().and_then(|id| texts.get(&id)) {
                            Some(core) => add(line_with(core, names, true), &mut lost),
                            None => add(
                                line_with(&Text::plain(t.full_plain()), names, true),
                                &mut lost,
                            ),
                        };
                        if !line.is_empty() {
                            parts.push((line, false));
                        }
                    }
                    Block::Placeholder(s) => {
                        let text = single_line(&s.text);
                        if !text.is_empty() {
                            let line =
                                add(styled_line(&text, RangeKind::Italic, "", names), &mut lost);
                            parts.push((line, false));
                        }
                    }
                    Block::File(f) => {
                        let line = add(
                            line_of(&Text::plain(format!("[{}]", single_line(&f.name))), names),
                            &mut lost,
                        );
                        parts.push((line, false));
                    }
                    Block::Image(_) | Block::Album(_) => {
                        for i in block.images() {
                            let word = if i.sticker {
                                crate::i18n::trc("@info:preview kind of message", "Sticker")
                                    .into_owned()
                            } else {
                                attachment_label(i.kind, 1).text
                            };
                            let line =
                                add(line_of(&Text::plain(format!("[{word}]")), names), &mut lost);
                            parts.push((line, false));
                        }
                    }
                }
            }
        }
        if row.kind != RowKind::System && note == Some(Note::Unjoined) {
            let word = crate::i18n::trc(
                "@info:placeholder in a saved transcript",
                "the rest of this message has not arrived yet",
            );
            let line = add(
                styled_line(&single_line(&word), RangeKind::Italic, "", names),
                &mut lost,
            );
            parts.push((line, false));
        }
        // The header line (a heading ends at its line's end), then the parts: a quote is its own
        // paragraph, the lines of the others hold together by a hard break each.
        out.push('\n');
        for (i, (text, quote)) in parts.iter().enumerate() {
            out.push_str(text);
            let next_joins = !quote && parts.get(i + 1).is_some_and(|(_, q)| !q);
            if *quote {
                out.push_str("\n\n");
            } else if next_joins {
                out.push_str("  \n");
            } else {
                out.push('\n');
            }
        }
        out.push('\n');
    }
    let text = if out.is_empty() {
        out
    } else {
        format!("{}\n", out.trim_end_matches('\n'))
    };
    Written {
        text,
        lost_styles: lost,
    }
}

/// `written` with one italic line on top that says how many disappearing messages of the selection
/// were left out (review R-M2 H1, his answer "One-line notice": Save as Markdown leaves them out and
/// says so in one line, where Export Selected asks with its tick). `n == 0` or a file with nothing
/// else in it (every selected message was one: the caller's [`SelectionMarkdown::Empty`]) gives
/// `written` as it is.
///
/// [`SelectionMarkdown::Empty`]: crate::source::SelectionMarkdown::Empty
pub fn with_left_out(written: Written, n: u32, names: &dyn Names) -> Written {
    if n == 0 || written.text.is_empty() {
        return written;
    }
    let word = crate::i18n::trnc(
        "@info:placeholder in a saved transcript",
        "%1 disappearing message was left out",
        "%1 disappearing messages were left out",
        u64::from(n),
    );
    let (line, lost) = styled_line(&single_line(&word), RangeKind::Italic, "", names);
    Written {
        text: format!("{line}\n\n{}", written.text),
        lost_styles: written.lost_styles + lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    use kourier_model::text::validate_range;
    use kourier_model::{RangeKind, TextRange, UserId};
    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestRng, TestRunner};
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

    use RangeKind::{Bold as B, Italic as I, Mono as M, Spoiler as P, Strike as S};

    /// Synthetic names: one plain, one that would act in Markdown, one that holds an address.
    struct TestNames;
    impl Names for TestNames {
        fn display_name(&self, user: &UserId) -> String {
            match user.value() {
                "olena" => "Olena".into(),
                "stars" => "*x*".into(),
                "site" => "https://evil.example".into(),
                _ => "Someone".into(),
            }
        }
    }

    fn user(name: &str) -> UserId {
        UserId::parse(&format!("aci:{name}")).expect("id")
    }

    fn link(url: &str) -> RangeKind {
        RangeKind::Link(url.into())
    }

    fn text(body: &str, ranges: &[(usize, usize, RangeKind)]) -> Text {
        Text {
            body: body.into(),
            ranges: ranges
                .iter()
                .map(|(start, len, kind)| TextRange {
                    start: *start as u32,
                    len: *len as u32,
                    kind: kind.clone(),
                })
                .collect(),
        }
    }

    thread_local! {
        /// The tables' helpers ask the oracle instead of comparing the file
        /// ([`the_parser_reads_every_row_back`]).
        static READ_BACK: Cell<bool> = const { Cell::new(false) };
    }

    /// A row's label, never its text, in a failure: the first character that differs and the sizes.
    #[track_caller]
    fn same(label: &str, got: &str, want: &str) {
        if got != want {
            let at = got
                .chars()
                .zip(want.chars())
                .take_while(|(a, b)| a == b)
                .count();
            panic!(
                "row {label:?}: differs at character {at} ({} against {} characters)",
                got.chars().count(),
                want.chars().count()
            );
        }
    }

    /// The row's file without its one final newline, which every file has.
    #[track_caller]
    fn body_of(label: &str, written: &Written) -> String {
        let body = written.text.strip_suffix('\n');
        assert!(body.is_some(), "row {label:?}: no final newline");
        assert!(
            !written.text.ends_with("\n\n") || written.text.trim_matches('\n').is_empty(),
            "row {label:?}: more than one final newline"
        );
        body.unwrap_or_default().to_owned()
    }

    /// `(label, body, ranges, the file without its final newline)`, nothing lost.
    type Row<'a> = (&'a str, &'a str, Vec<(usize, usize, RangeKind)>, &'a str);

    #[track_caller]
    fn rows(rows: &[Row<'_>]) {
        for (label, body, ranges, want) in rows {
            let message = text(body, ranges);
            let written = write(&message, &TestNames);
            if READ_BACK.get() {
                read_back(label, &message, &written);
                continue;
            }
            same(label, &body_of(label, &written), want);
            assert_eq!(
                written.lost_styles, 0,
                "row {label:?}: a style counted lost"
            );
        }
    }

    /// Plain texts: `(body, the file without its final newline)`; a failure names the row's number.
    #[track_caller]
    fn plain(rows_: &[(&str, &str)]) {
        for (i, (body, want)) in rows_.iter().enumerate() {
            let label = format!("plain {i}");
            let message = Text::plain(*body);
            let written = write(&message, &TestNames);
            if READ_BACK.get() {
                read_back(&label, &message, &written);
                continue;
            }
            same(&label, &body_of(&label, &written), want);
            assert_eq!(
                written.lost_styles, 0,
                "row {label:?}: a style counted lost"
            );
        }
    }

    /// `(label, body, ranges, the file without its final newline, how many styles it lost)`.
    type LossyRow<'a> = (
        &'a str,
        &'a str,
        Vec<(usize, usize, RangeKind)>,
        &'a str,
        u32,
    );

    #[track_caller]
    fn lossy(rows: &[LossyRow<'_>]) {
        for (label, body, ranges, want, lost) in rows {
            let message = text(body, ranges);
            let written = write(&message, &TestNames);
            if READ_BACK.get() {
                read_back(label, &message, &written);
                continue;
            }
            same(label, &body_of(label, &written), want);
            assert_eq!(written.lost_styles, *lost, "row {label:?}: the count");
        }
    }

    #[test]
    fn every_style_and_overlap() {
        rows(&[
            ("bold", "a", vec![(0, 1, B)], "**a**"),
            ("italic", "a", vec![(0, 1, I)], "*a*"),
            ("strike", "a", vec![(0, 1, S)], "~~a~~"),
            ("spoiler", "a", vec![(0, 1, P)], "||a||"),
            ("code", "a", vec![(0, 1, M)], "`a`"),
            // Spaces go outside the markers; a run of only spaces has none.
            ("edges", "a b c", vec![(1, 3, B)], "a **b** c"),
            ("edges in code", "a b c", vec![(1, 3, M)], "a `b` c"),
            ("edges in a spoiler", "a b c", vec![(1, 3, P)], "a ||b|| c"),
            ("only a space", "a b", vec![(1, 1, B)], "a b"),
            ("only a space in code", "a b", vec![(1, 1, M)], "a b"),
            // W1: what ends later is outer; a tie is bold, italic, strike; code is innermost.
            (
                "italic ends later",
                "abcdefgh",
                vec![(0, 8, I), (0, 4, B)],
                "***abcd**efgh*",
            ),
            (
                "bold ends later",
                "abcdefgh",
                vec![(0, 4, I), (0, 8, B)],
                "***abcd*efgh**",
            ),
            (
                "a tie",
                "a",
                vec![(0, 1, S), (0, 1, I), (0, 1, B)],
                "***~~a~~***",
            ),
            (
                "code inside",
                "a",
                vec![(0, 1, M), (0, 1, S), (0, 1, B)],
                "**~~`a`~~**",
            ),
            (
                "inside a word",
                "abc",
                vec![(0, 3, B), (1, 1, I)],
                "**a*b*c**",
            ),
            (
                "a spoiler is outer in a tie",
                "ab",
                vec![(0, 2, B), (0, 2, P)],
                "||**ab**||",
            ),
            (
                "a spoiler crosses",
                "abc",
                vec![(0, 2, B), (1, 2, P)],
                "**a||b||**||c||",
            ),
            // Crossings with strike are written.
            (
                "bold, strike",
                "abcdefgh",
                vec![(0, 5, B), (3, 5, S)],
                "**abc~~de~~**~~fgh~~",
            ),
            (
                "strike, bold",
                "abcdefgh",
                vec![(0, 5, S), (3, 5, B)],
                "~~abc**de**~~**fgh**",
            ),
            // They cross around a strike that stands between them: no `*` run has a close and an open.
            (
                "around a strike",
                "abcde",
                vec![(0, 3, B), (1, 3, S), (2, 3, I)],
                "**a~~b*c*~~**~~*d*~~*e*",
            ),
            // Bold and italic with a space between do not touch in the source.
            (
                "a space between",
                "a b",
                vec![(0, 2, B), (2, 1, I)],
                "**a** *b*",
            ),
            // W6: a run that writes nothing has no markers.
            ("empty strike", "\u{7}\nabc", vec![(0, 1, S)], "\nabc"),
            ("empty bold", "\u{FFFC}\nabc", vec![(0, 3, B)], "\nabc"),
        ]);
    }

    /// W2, W4 and W3's last resort, each with its count.
    #[test]
    fn a_style_that_cannot_be_written_is_counted() {
        lossy(&[
            (
                "crossing",
                "abcdefgh",
                vec![(0, 5, B), (3, 5, I)],
                "**abc*de***fgh",
                1,
            ),
            (
                "crossing",
                "abcdefgh",
                vec![(0, 5, I), (3, 5, B)],
                "*abc**de***fgh",
                1,
            ),
            ("touching", "ab", vec![(0, 1, B), (1, 1, I)], "**a**b", 1),
            ("touching", "ab", vec![(0, 1, I), (1, 1, B)], "*a*b", 1),
            // The strike between them does not save the crossing, and stays.
            (
                "crossing around a strike",
                "abcde",
                vec![(0, 4, B), (1, 2, S), (2, 3, I)],
                "**a~~b*c*~~*d***e",
                1,
            ),
            // W4: the letter before the inner opener becomes a reference.
            (
                "nested",
                "abc",
                vec![(0, 3, I), (0, 1, B), (2, 1, B)],
                "***a**&#98;**c***",
                0,
            ),
            // W4: punctuation after it: no reference can stop it, the inner style goes.
            (
                "nested",
                "ab.d",
                vec![(0, 4, I), (0, 1, B), (2, 2, B)],
                "***a**b.d*",
                1,
            ),
            // W4 after a cut: the strike's end closes the bold, which reopens with the italic as `***`.
            (
                "nested after a cut by a strike",
                "abcd.f",
                vec![(0, 2, S), (1, 5, B), (2, 1, I), (4, 1, I)],
                "~~a**b**~~***c*d.f**",
                1,
            ),
            // W3: no reference can be written for a noncharacter (a reader need not decode it).
            (
                "noncharacter",
                "a.\u{FDD0}",
                vec![(0, 2, B)],
                "a.\u{FDD0}",
                1,
            ),
            // Lost styles add up over the lines.
            (
                "two lines",
                "ab\nab",
                vec![(0, 1, B), (1, 1, I), (3, 1, B), (4, 1, I)],
                "**a**b  \n**a**b",
                2,
            ),
        ]);
    }

    /// W3: a marker that fails its role gets the character beside it written as a reference.
    #[test]
    fn markers_beside_punctuation() {
        rows(&[
            (
                "close, then a letter",
                "a.b",
                vec![(0, 2, B)],
                "**a.**&#98;",
            ),
            ("a letter, then open", "a.b", vec![(1, 2, B)], "&#97;**.b**"),
            ("brackets", "(a)b", vec![(0, 3, B)], "**(a)**&#98;"),
            ("code", "xy", vec![(0, 1, M), (0, 1, B)], "**`x`**&#121;"),
            ("a spoiler", "ab", vec![(0, 1, P), (0, 1, B)], "||**a**||b"),
            ("italic", "a.b", vec![(0, 2, I)], "*a.*&#98;"),
            // A reference has punctuation on its other side too.
            (
                "cascade",
                "ab.c",
                vec![(1, 3, B), (2, 2, S)],
                "&#97;**&#98;~~.c~~**",
            ),
            // One character between two markers is written once.
            (
                "shared",
                "a.b.c",
                vec![(0, 2, B), (3, 2, B)],
                "**a.**&#98;**.c**",
            ),
            // A symbol or an emoji must pass under CommonMark 0.31 and the older rule (M3).
            (
                "emoji, then open",
                "😀.b",
                vec![(4, 2, B)],
                "&#128512;**.b**",
            ),
            ("emoji, then close", "😀b", vec![(0, 4, B)], "**😀**&#98;"),
            (
                "a letter, then an emoji",
                "a😀",
                vec![(1, 4, B)],
                "&#97;**😀**",
            ),
            (
                "close, then an emoji",
                "a.😀",
                vec![(0, 2, B)],
                "**a.**&#128512;",
            ),
            (
                "emoji on both sides",
                "😀😀😀",
                vec![(4, 4, B)],
                "😀**😀**😀",
            ),
            // A format character is a letter to a reader, though no letter to Rust: it helps no marker.
            (
                "a format character, then an emoji",
                "\u{200F}😀",
                vec![(3, 4, B)],
                "&#8207;**😀**",
            ),
            (
                "an emoji, then a format character",
                "😀\u{200F}",
                vec![(0, 4, B)],
                "**😀**&#8207;",
            ),
            (
                "a circled letter is a symbol",
                "Ⓐb",
                vec![(0, 3, B)],
                "**Ⓐ**&#98;",
            ),
            // The same judge for `~~`, which the oracle's parser cannot see.
            ("strike", "a.b", vec![(1, 2, S)], "&#97;~~.b~~"),
            ("strike", "a.b", vec![(0, 2, S)], "~~a.~~&#98;"),
            ("strike, emoji", "😀.b", vec![(4, 2, S)], "&#128512;~~.b~~"),
            // "Space" is Unicode's Zs: at a run's edge it goes outside too.
            ("no-break space", "\u{A0}a", vec![(0, 3, B)], "&#160;**a**"),
            ("ideographic space", "a\u{3000}", vec![(0, 4, B)], "**a**"),
            (
                "en space inside",
                "a\u{2002}b\u{2002}",
                vec![(0, 5, B)],
                "**a\u{2002}b**",
            ),
            // A cut can reopen a style at a space; a reference is the only way.
            (
                "reopened at a space",
                "ab c",
                vec![(0, 2, S), (1, 3, B)],
                "~~a**b**~~**&#32;c**",
            ),
        ]);
    }

    #[test]
    fn a_line_that_would_be_a_block() {
        plain(&[
            // By CommonMark's own conditions: nothing here acts (M2).
            ("10.30 x", "10.30 x"),
            ("+380", "+380"),
            ("#тег", "#тег"),
            ("1.5 x", "1.5 x"),
            ("-5", "-5"),
            ("=x", "=x"),
            ("= x", "= x"),
            ("#######", "#######"),
            ("####### x", "####### x"),
            ("1234567890. x", "1234567890. x"),
            ("a # b", "a # b"),
            ("a > b", "a > b"),
            ("a - b", "a - b"),
            ("1 2. x", "1 2. x"),
            // Each of these would make a block, with exactly one backslash.
            ("1.", "1\\."),
            ("1. x", "1\\. x"),
            ("1) x", "1\\) x"),
            ("123456789. x", "123456789\\. x"),
            ("-", "\\-"),
            ("- x", "\\- x"),
            ("-\tx", "\\-\tx"),
            ("+", "\\+"),
            ("+ x", "\\+ x"),
            ("---", "\\---"),
            ("--", "\\--"),
            ("- - -", "\\- - -"),
            ("-- -", "\\-- -"),
            ("===", "\\==="),
            ("=", "\\="),
            ("# x", "\\# x"),
            ("#", "\\#"),
            ("###### x", "\\###### x"),
            ("#\tx", "\\#\tx"),
            ("> x", "\\> x"),
            (">x", "\\>x"),
            // What the anywhere rule covers.
            ("```", "\\`\\`\\`"),
            ("~~~", "\\~\\~\\~"),
            ("<div>", "\\<div>"),
            ("***", "\\*\\*\\*"),
            ("___", "\\_\\_\\_"),
            ("* x", "\\* x"),
            ("[a]: b", "\\[a]: b"),
            // No line is indented code; the rule is judged after the references.
            ("    x", "&#32;&#32;&#32;&#32;x"),
            ("\tx", "&#9;x"),
            (" \t x", "&#32;&#9;&#32;x"),
            ("  # x", "&#32;&#32;\\# x"),
            ("  1. x", "&#32;&#32;1\\. x"),
            // Under a line of text a line can be a heading's underline.
            ("a\n---", "a  \n\\---"),
            ("a\n=", "a  \n\\="),
            ("a\n=x", "a  \n=x"),
            ("a\n> b", "a  \n\\> b"),
            ("a\n1. b", "a  \n1\\. b"),
            ("a\n    b", "a  \n&#32;&#32;&#32;&#32;b"),
            // A reference is no space to a list mark (a line of only `-` and spaces keeps its backslash).
            ("- \nb", "\\-&#32;  \nb"),
            ("-x \nb", "-x&#32;  \nb"),
        ]);
        // A marker first: no line start at all.
        rows(&[
            ("bold first", "# x", vec![(0, 3, B)], "**# x**"),
            (
                "bold after the digits",
                "1. x",
                vec![(1, 1, B)],
                "&#49;**.** x",
            ),
        ]);
    }

    #[test]
    fn characters_that_would_act_inline() {
        plain(&[
            ("2*3*4", "2\\*3\\*4"),
            ("snake_case", "snake_case"),
            ("я_я", "я_я"),
            ("_a_", "\\_a\\_"),
            // RA-1: a circled or squared letter is a symbol to CommonMark 0.31.
            ("Ⓐ_b_Ⓒ", r"Ⓐ\_b\_Ⓒ"),
            ("🅰_b_🅱", r"🅰\_b\_🅱"),
            ("a_ b", "a\\_ b"),
            ("a _b", "a \\_b"),
            ("[a](b)", "\\[a](b)"),
            ("[1]", "\\[1]"),
            ("![a](b)", "!\\[a](b)"),
            ("!a", "!a"),
            ("<b>", "\\<b>"),
            ("a < b", "a \\< b"),
            ("a > b", "a > b"),
            ("&amp;", "\\&amp;"),
            ("&#35;", "\\&#35;"),
            ("&#x23;", "\\&#x23;"),
            ("AT&T;", "AT\\&T;"),
            ("a & b", "a & b"),
            ("AT&T", "AT&T"),
            ("&;", "&;"),
            ("a|b", "a\\|b"),
            ("~x~", "\\~x\\~"),
            ("a\\b", "a\\\\b"),
            ("a`b", "a\\`b"),
            (
                "Зустріч о 10:30, вул. Садова 3.",
                "Зустріч о 10:30, вул. Садова 3.",
            ),
            (
                "(a) \"b\" 'c' {d} $e$ ^f^ %g% ?h! @i",
                "(a) \"b\" 'c' {d} \\$e\\$ ^f^ %g% ?h! @i",
            ),
        ]);
        // `_` is judged in the source, in pass two: a marker or a reference is no letter.
        rows(&[
            (
                "beside markers",
                "a_b_c",
                vec![(0, 1, B), (4, 1, B)],
                "**a**\\_b\\_**c**",
            ),
            (
                "beside a reference",
                "a.b_c",
                vec![(0, 2, B)],
                "**a.**&#98;\\_c",
            ),
        ]);
    }

    #[test]
    fn code_holds_its_backticks() {
        rows(&[
            ("inside", "a`b", vec![(0, 3, M)], "``a`b``"),
            ("two inside", "a``b`c", vec![(0, 6, M)], "```a``b`c```"),
            ("at the start", "`a", vec![(0, 2, M)], "`` `a ``"),
            ("at the end", "a`", vec![(0, 2, M)], "`` a` ``"),
            ("only backticks", "``", vec![(0, 2, M)], "``` `` ```"),
            (
                "over a line break",
                "a`b\nc",
                vec![(0, 5, M)],
                "``a`b``  \n`c`",
            ),
            (
                "nothing is escaped",
                "*<a>\\_",
                vec![(0, 6, M)],
                "`*<a>\\_`",
            ),
            // W5: a cut by another style leaves a space at both edges; CommonMark strips one pair.
            (
                "spaces at both",
                "a b c",
                vec![(0, 5, M), (0, 1, B), (4, 1, B)],
                "**`a`**`  b  `**`c`**",
            ),
            (
                "all spaces",
                "a b",
                vec![(0, 3, M), (0, 1, B), (2, 1, B)],
                "**`a`**` `**`b`**",
            ),
            (
                "a space at one edge",
                "a b",
                vec![(0, 3, M), (0, 1, B)],
                "**`a`**` b`",
            ),
            (
                "a marker between",
                "ab",
                vec![(0, 2, M), (0, 1, B)],
                "**`a`**`b`",
            ),
            (
                "a literal backtick beside",
                "`a`",
                vec![(1, 1, M)],
                "\\``a`\\`",
            ),
        ]);
    }

    #[test]
    fn links() {
        let u = "https://x.y";
        rows(&[
            (
                "a range",
                "see here",
                vec![(4, 4, link(u))],
                "see [here](<https://x.y>)",
            ),
            (
                "its address is trimmed",
                "here",
                vec![(0, 4, link(" https://x.y "))],
                "[here](<https://x.y>)",
            ),
            // Refused, the text stays.
            (
                "javascript",
                "see here",
                vec![(4, 4, link("javascript:alert(1)"))],
                "see here",
            ),
            (
                "sneaky",
                "see here",
                vec![(4, 4, link("https://bank.example@evil.example"))],
                "see here",
            ),
            (
                "a hidden character",
                "see here",
                vec![(4, 4, link("https://x\u{200B}y.example"))],
                "see here",
            ),
            // L9: in the file only http and https.
            (
                "sgnl",
                "join",
                vec![(0, 4, link("sgnl://signal.group/x"))],
                "join",
            ),
            (
                "upper case",
                "here",
                vec![(0, 4, link("HTTP://x.y"))],
                "[here](<HTTP://x.y>)",
            ),
            // A range keeps its form, also when its text is its address.
            (
                "spelled as its address",
                "https://x.y",
                vec![(0, 11, link(u))],
                "[https://x.y](<https://x.y>)",
            ),
            // What the text holds by itself.
            (
                "a bare url",
                "go https://x.y/a_b now",
                vec![],
                "go <https://x.y/a_b> now",
            ),
            ("as it is", "HTTPS://X.Y/*a*", vec![], "<HTTPS://X.Y/*a>\\*"),
            (
                "a bare domain",
                "go example.org now",
                vec![],
                "go [example.org](<https://example.org>) now",
            ),
            (
                "with a path",
                "example.org/a_b",
                vec![],
                "[example.org/a_b](<https://example.org/a_b>)",
            ),
            // A reference in it reads differently in the two forms.
            (
                "a reference",
                "https://x.y/?a&copy;=2",
                vec![],
                "[https://x.y/?a\\&copy;=2](<https://x.y/?a&amp;copy;=2>)",
            ),
            (
                "an ampersand alone",
                "https://x.y/?a=1&b=2",
                vec![],
                "<https://x.y/?a=1&b=2>",
            ),
            (
                "a backslash in it",
                "https://x.y/a\\b",
                vec![],
                "[https://x.y/a\\\\b](<https://x.y/a\\\\b>)",
            ),
            // H3: one row per class.
            (
                "] in its text",
                "a]b",
                vec![(0, 3, link(u))],
                "[a\\]b](<https://x.y>)",
            ),
            ("] in plain text", "a]b", vec![], "a]b"),
            (
                "[ in its text",
                "a[b",
                vec![(0, 3, link(u))],
                "[a\\[b](<https://x.y>)",
            ),
            (
                "> in the url",
                "t",
                vec![(0, 1, link("https://a.b/>](https://evil"))],
                "[t](<https://a.b/\\>](https://evil>)",
            ),
            (
                "< in the url",
                "t",
                vec![(0, 1, link("https://a.b/<x"))],
                "[t](<https://a.b/\\<x>)",
            ),
            (
                "\\ in the url",
                "t",
                vec![(0, 1, link("https://a.b/x\\_y"))],
                "[t](<https://a.b/x\\\\_y>)",
            ),
            (
                ") in the url",
                "t",
                vec![(0, 1, link("https://a.b/x)y"))],
                "[t](<https://a.b/x)y>)",
            ),
            (
                "& in the url",
                "t",
                vec![(0, 1, link("https://a.b/?a&b"))],
                "[t](<https://a.b/?a&amp;b>)",
            ),
            // A style crossing a link's edge, a style inside, a style on all of a bare url.
            (
                "crossing",
                "abc",
                vec![(0, 3, B), (1, 1, link(u))],
                "**a**[**b**](<https://x.y>)**c**",
            ),
            (
                "inside",
                "abc",
                vec![(1, 1, B), (0, 3, link(u))],
                "[a**b**c](<https://x.y>)",
            ),
            (
                "on a bare url",
                "https://x.y",
                vec![(0, 11, B)],
                "[**https://x.y**](<https://x.y>)",
            ),
            (
                "a space at the edge",
                "a b",
                vec![(0, 3, B), (2, 1, link(u))],
                "**a** [**b**](<https://x.y>)",
            ),
            // Code that touches a match: the bubble makes no link, nor does the file.
            (
                "code",
                "see https://a.b",
                vec![(4, 11, M)],
                "see `https://a.b`",
            ),
            // L8: every line its own link; over nothing, nothing.
            (
                "two lines",
                "a\nb",
                vec![(0, 3, link(u))],
                "[a](<https://x.y>)  \n[b](<https://x.y>)",
            ),
            ("only spaces", "a  b", vec![(1, 2, link(u))], "a  b"),
            (
                "a dropped character",
                "a\u{7}b",
                vec![(1, 1, link(u))],
                "ab",
            ),
            (
                "a dropped character with its own link",
                "a\u{7}b",
                vec![(0, 3, link(u)), (1, 1, link("https://z.y"))],
                "[ab](<https://x.y>)",
            ),
            (
                "a dropped character alone",
                "a\n\u{7}\nb",
                vec![(2, 1, link(u))],
                "a\n\nb",
            ),
            // Two links side by side, and `!` before one would make it a picture.
            (
                "side by side",
                "ab",
                vec![(0, 1, link(u)), (1, 1, link("https://z.y"))],
                "[a](<https://x.y>)[b](<https://z.y>)",
            ),
            (
                "a picture",
                "!a",
                vec![(1, 1, link(u))],
                "\\![a](<https://x.y>)",
            ),
            ("no picture", "!https://x.y", vec![], "!<https://x.y>"),
        ]);
    }

    /// L7: `http\://` and `www\.` on every token that is no link, in any case.
    #[test]
    fn a_bare_address_that_is_no_link_cannot_become_one() {
        plain(&[
            (
                "https://bank.example@evil.example",
                "https\\://bank.example@evil.example",
            ),
            ("HTTP://a@b.c", "HTTP\\://a@b.c"),
            ("xhttp://a.b", "xhttp\\://a.b"),
            ("ftp://a.b", "ftp\\://a.b"),
            ("www.example.invalid", "www\\.example.invalid"),
            ("WWW.example.invalid", "WWW\\.example.invalid"),
            // Not an address: as written.
            ("http: //a", "http: //a"),
            ("10:30//", "10:30//"),
            ("ww.example.invalid", "ww.example.invalid"),
        ]);
        rows(&[
            // In a link's text it needs nothing: links do not nest.
            (
                "an address in a link's text",
                "http://a@b.c",
                vec![(0, 12, link("https://x.y"))],
                "[http://a@b.c](<https://x.y>)",
            ),
            (
                "in a link",
                "www.a",
                vec![(0, 5, link("https://x.y"))],
                "[www.a](<https://x.y>)",
            ),
            (
                "a marker between",
                "http://a@b.c",
                vec![(4, 3, B)],
                "htt&#112;**://**&#97;@b.c",
            ),
            (
                "a mention's label",
                "\u{FFFC}",
                vec![(0, 3, RangeKind::Mention(user("site")))],
                "@https\\://evil.example",
            ),
            (
                "under a style",
                "www.a.invalid",
                vec![(0, 13, B)],
                "**www\\.a.invalid**",
            ),
        ]);
    }

    #[test]
    fn a_mention_is_the_bubbles_label() {
        let olena = RangeKind::Mention(user("olena"));
        let stars = RangeKind::Mention(user("stars"));
        rows(&[
            (
                "plain",
                "hi \u{FFFC}!",
                vec![(3, 3, olena.clone())],
                "hi @Olena!",
            ),
            (
                "escaped",
                "\u{FFFC}",
                vec![(0, 3, stars.clone())],
                "@\\*x\\*",
            ),
            (
                "everyone",
                "\u{FFFC}",
                vec![(0, 3, RangeKind::MentionAll)],
                "@everyone",
            ),
            (
                "under a spoiler",
                "\u{FFFC}",
                vec![(0, 3, olena.clone()), (0, 3, P)],
                "||@Olena||",
            ),
            (
                "in a link",
                "\u{FFFC}",
                vec![(0, 3, olena.clone()), (0, 3, link("https://x.y"))],
                "[@Olena](<https://x.y>)",
            ),
            (
                "bold is a style of its own",
                "\u{FFFC}",
                vec![(0, 3, olena.clone()), (0, 3, B)],
                "**@Olena**",
            ),
            // One mention per placeholder: the one the bubble shows, the last stored.
            (
                "two on one",
                "\u{FFFC}",
                vec![(0, 3, stars), (0, 3, olena)],
                "@Olena",
            ),
            // A placeholder no mention lies on is dropped, as the bubble drops it.
            ("lone", "a\u{FFFC}b", vec![], "ab"),
            (
                "a range that is no mention",
                "a\u{FFFC}",
                vec![(0, 1, RangeKind::Mention(user("olena")))],
                "a",
            ),
        ]);
    }

    #[test]
    fn line_breaks() {
        plain(&[
            ("a\nb", "a  \nb"),
            ("a\u{2028}b", "a  \nb"),
            ("a\u{2029}b", "a  \nb"),
            ("a\r\nb", "a  \nb"),
            // An empty line is a paragraph break; the raw file keeps a run of them.
            ("a\n\nb", "a\n\nb"),
            ("a\n\n\nb", "a\n\n\nb"),
            ("\n\na", "\n\na"),
            // Spaces at a line's end are references, also before an empty line.
            ("a  \nb", "a&#32;&#32;  \nb"),
            ("a\t\nb", "a&#9;  \nb"),
            ("x  \n\ny", "x&#32;&#32;\n\ny"),
            ("a\n \nb", "a  \n&#32;  \nb"),
            // The end of the text as the bubble trims it; dropped characters leave no line.
            ("a \n ", "a"),
            ("a\n\u{7}", "a"),
            ("a\u{7}b", "ab"),
            ("\u{7}", ""),
            // A tab inside stays; any Unicode space at a line's edge is a reference.
            ("a\tb", "a\tb"),
            ("a\u{A0}\nb", "a&#160;  \nb"),
            ("\u{3000}a", "&#12288;a"),
            ("a\u{A0}b", "a\u{A0}b"),
            // The file starts with no byte order mark (M4); inside a text it is a character.
            ("\u{FEFF}# x", "&#65279;# x"),
            ("a\u{FEFF}b", "a\u{FEFF}b"),
        ]);
        rows(&[
            (
                "a style closes and reopens",
                "a\nb",
                vec![(0, 3, B)],
                "**a**  \n**b**",
            ),
            ("code too", "a\nb", vec![(0, 3, M)], "`a`  \n`b`"),
            (
                "a reference before the break",
                "a.b \nc",
                vec![(0, 2, B)],
                "**a.**&#98;&#32;  \nc",
            ),
            (
                "a marker ends the line",
                "a\nb",
                vec![(0, 1, B)],
                "**a**  \nb",
            ),
        ]);
    }

    #[test]
    fn an_open_bidi_control_does_not_reach_a_link() {
        plain(&[
            ("\u{202E}a https://x.y", "\u{2060}a <https://x.y>"),
            (
                "\u{2067}a https://x.y\u{2069}",
                "\u{2060}a <https://x.y>\u{2069}",
            ),
            // Closed before the link: as sent. No link: as sent.
            (
                "\u{202E}a\u{202C} https://x.y",
                "\u{202E}a\u{202C} <https://x.y>",
            ),
            (
                "\u{2067}a\u{2069} https://x.y",
                "\u{2067}a\u{2069} <https://x.y>",
            ),
            ("\u{202E}a", "\u{202E}a"),
            ("\u{200F}שלום\u{200F}", "\u{200F}שלום\u{200F}"),
            // Over a line break too, as the bubble has it.
            ("\u{202E}a\nhttps://x.y", "\u{2060}a  \n<https://x.y>"),
        ]);
        rows(&[
            // Every line of a link is a link that starts.
            (
                "a control inside a link's first line",
                "\u{202E}a\nb",
                vec![(0, 6, link("https://x.y"))],
                "[\u{2060}a](<https://x.y>)  \n[b](<https://x.y>)",
            ),
            // RA-2: the file is read raw, so an override opened inside the text must not stay open
            // over `](<address>)` (the bubble never draws the address after the text).
            (
                "a control opened inside a link, on one line",
                "a\u{202E}b",
                vec![(0, 5, link("https://x.y/moc.evil"))],
                "[a\u{2060}b](<https://x.y/moc.evil>)",
            ),
            (
                "a control opened and closed inside a link",
                "a\u{202E}b\u{202C}",
                vec![(0, 8, link("https://x.y"))],
                "[a\u{202E}b\u{202C}](<https://x.y>)",
            ),
            (
                "an isolate opened in a link, closed after it",
                "\u{2067}a\u{2069}",
                vec![(0, 4, link("https://x.y"))],
                "[\u{2060}a](<https://x.y>)\u{2069}",
            ),
            // In the file a `sgnl:` address is no link, so it starts none.
            (
                "no link in the file",
                "\u{202E}a",
                vec![(3, 1, link("sgnl://x"))],
                "\u{202E}a",
            ),
        ]);
    }

    #[test]
    fn the_written_text_stays_out_of_a_log() {
        let written = write(&Text::plain("a secret"), &TestNames);
        assert!(written.text.contains("secret"));
        assert!(!format!("{written:?}").contains("secret"));
    }

    // The oracle (C2). `pulldown-cmark` reads the file; a judge compares what it read with what the
    // message says, which the judge builds from the ranges alone, never from the writer's tokens
    // (H2). A refusal names a class and a position, never a text.

    /// One character as the reader saw it. A line end inside a paragraph is `\n`, a paragraph break
    /// `\n` with [`PARAGRAPH`].
    #[derive(Clone)]
    struct Seen {
        ch: char,
        styles: u8,
        href: Option<String>,
    }

    /// The style bit a paragraph break has in [`Seen`]: no style of the writer has it.
    const PARAGRAPH: u8 = 1 << 7;

    /// One character as the message says it should be read.
    #[derive(Clone)]
    struct Said {
        seen: Seen,
        /// The link is one the text holds by itself: a link cuts a run, and two links with one
        /// address side by side are two when one of them is a range.
        found: bool,
        /// It stands on a line where [`may_lose`] holds.
        may_lose: bool,
    }

    /// Why the judge refuses a file.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Refused {
        /// Something the writer did not write: a block, HTML, a picture, a soft break.
        Markup(&'static str),
        /// The text differs at this character of the reading.
        Text(usize),
        /// A style differs at this character.
        Style(usize),
        /// A link or its address differs at this character.
        Link(usize),
        /// A spoiler's markers do not stand as the ranges say, at this character.
        Spoiler(usize),
        /// `lost_styles` above 0 does not go with characters that differ.
        Count,
    }

    impl Refused {
        fn class(self) -> &'static str {
            match self {
                Refused::Markup(_) => "markup",
                Refused::Text(_) => "text",
                Refused::Style(_) => "style",
                Refused::Link(_) => "link",
                Refused::Spoiler(_) => "spoiler",
                Refused::Count => "count",
            }
        }
    }

    /// What the reader made of a file. It knows inline styles, links, line ends and paragraphs; every
    /// other thing is markup the writer did not write.
    fn read(file: &str) -> Result<Vec<Seen>, Refused> {
        let mut chars = Vec::with_capacity(file.len());
        let (mut bold, mut italic, mut strike) = (0u32, 0u32, 0u32);
        let mut href: Option<String> = None;
        let mut paragraphs = 0u32;
        for event in Parser::new_ext(file, Options::ENABLE_STRIKETHROUGH) {
            let on = |bits: u8, n: u32| if n > 0 { bits } else { 0 };
            let styles = on(BOLD, bold) | on(ITALIC, italic) | on(STRIKE, strike);
            match event {
                Event::Start(Tag::Paragraph) => {
                    if paragraphs > 0 {
                        chars.push(Seen {
                            ch: '\n',
                            styles: PARAGRAPH,
                            href: None,
                        });
                    }
                    paragraphs += 1;
                }
                Event::Start(Tag::Strong) => bold += 1,
                Event::Start(Tag::Emphasis) => italic += 1,
                Event::Start(Tag::Strikethrough) => strike += 1,
                Event::End(TagEnd::Strong) => bold -= 1,
                Event::End(TagEnd::Emphasis) => italic -= 1,
                Event::End(TagEnd::Strikethrough) => strike -= 1,
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if href.replace(dest_url.to_string()).is_some() {
                        return Err(Refused::Markup("a link in a link"));
                    }
                }
                Event::End(TagEnd::Link) => href = None,
                Event::End(TagEnd::Paragraph) => {}
                Event::Text(text) => chars.extend(text.chars().map(|ch| Seen {
                    ch,
                    styles,
                    href: href.clone(),
                })),
                Event::Code(code) => chars.extend(code.chars().map(|ch| Seen {
                    ch,
                    styles: styles | MONO,
                    href: href.clone(),
                })),
                Event::HardBreak => chars.push(Seen {
                    ch: '\n',
                    styles: 0,
                    href: None,
                }),
                Event::SoftBreak => return Err(Refused::Markup("a soft break")),
                Event::Html(_) | Event::InlineHtml(_) => return Err(Refused::Markup("HTML")),
                Event::Start(Tag::Image { .. }) => return Err(Refused::Markup("a picture")),
                Event::Rule => return Err(Refused::Markup("a rule")),
                _ => return Err(Refused::Markup("a block")),
            }
        }
        Ok(chars)
    }

    /// Whether the line has a bold and an italic that cross, touch or share an edge (H2), or a
    /// noncharacter (W3's only drop). Judged on the runs the ranges give, after spaces moved out, in
    /// each piece between two links, where the writer closes both; and again in each piece between two
    /// edges of a strike or a spoiler, where it may close and reopen them, which makes an edge they
    /// share.
    fn may_lose(line: &[Said]) -> bool {
        let same_link = |a: &Said, b: &Said| a.seen.href == b.seen.href && a.found == b.found;
        let runs = |style: u8, piece: &[Said]| {
            let mut out: Vec<(usize, usize)> = Vec::new();
            for (i, c) in piece.iter().enumerate() {
                if c.seen.styles & style != 0 {
                    match out.last_mut() {
                        Some((_, end)) if *end == i => *end = i + 1,
                        _ => out.push((i, i + 1)),
                    }
                }
            }
            out
        };
        let meet = |piece: &[Said]| {
            let italics = runs(ITALIC, piece);
            runs(BOLD, piece).iter().any(|&(bs, be)| {
                italics.iter().any(|&(is, ie)| {
                    let cross = (bs < is && is < be && be < ie) || (is < bs && bs < ie && ie < be);
                    let touch = be == is || ie == bs;
                    let edge = bs == is || be == ie;
                    cross || touch || edge
                })
            })
        };
        line.iter().any(|c| is_noncharacter(c.seen.ch))
            || line.chunk_by(same_link).any(meet)
            || line
                .chunk_by(|a, b| {
                    same_link(a, b)
                        && a.seen.styles & (STRIKE | SPOILER) == b.seen.styles & (STRIKE | SPOILER)
                })
                .any(meet)
    }

    /// M4: a link over only spaces writes nothing, and a space at the edge of a style goes outside.
    /// A link cuts a run.
    fn spaces_moved_out(line: &mut [Said]) {
        let same_link = |a: &Said, b: &Said| a.seen.href == b.seen.href && a.found == b.found;
        for piece in line.chunk_by_mut(|a, b| same_link(a, b)) {
            if piece.iter().all(|c| c.seen.ch.is_whitespace()) {
                for c in piece.iter_mut() {
                    c.seen.href = None;
                    c.found = false;
                }
            }
        }
        for style in [BOLD, ITALIC, STRIKE, SPOILER, MONO] {
            for piece in line.chunk_by_mut(|a, b| {
                same_link(a, b) && a.seen.styles & style == b.seen.styles & style
            }) {
                if piece[0].seen.styles & style == 0 {
                    continue;
                }
                for c in piece.iter_mut().take_while(|c| c.seen.ch.is_whitespace()) {
                    c.seen.styles &= !style;
                }
                for c in piece
                    .iter_mut()
                    .rev()
                    .take_while(|c| c.seen.ch.is_whitespace())
                {
                    c.seen.styles &= !style;
                }
            }
        }
    }

    /// The lines of a message as it should be read, from its ranges alone. Normalised, and only so
    /// (M4): U+2028 and U+2029 are line ends; dropped controls and a lone U+FFFC are gone; spaces moved
    /// out of a style. The rest of M4's list is in [`said_flat`] and [`bidi_expected`].
    fn said_lines(text: &Text) -> Vec<Vec<Said>> {
        let body = text.body.as_str();
        let end = body.trim_end().len();
        let valid: Vec<(usize, usize, &RangeKind)> = text
            .ranges
            .iter()
            .filter(|r| validate_range(body, r).is_ok())
            .map(|r| (r.start as usize, (r.start + r.len) as usize, &r.kind))
            .collect();
        // What the text holds by itself is a link unless a link or code touches it.
        let bare: Vec<(usize, usize, String)> = richtext::find_urls(body)
            .into_iter()
            .filter(|(s, e)| {
                !valid
                    .iter()
                    .any(|(rs, re, k)| matches!(k, RangeKind::Link(_) | M) && rs < e && s < re)
            })
            .map(|(s, e)| (s, e, richtext::href_of_match(&body[s..e])))
            .collect();
        let web = |href: &str| {
            let low = href.to_ascii_lowercase();
            low.starts_with("http://") || low.starts_with("https://")
        };

        let mut lines: Vec<Vec<Said>> = vec![Vec::new()];
        for (at, ch) in body[..end].char_indices() {
            if matches!(ch, '\n' | '\u{2028}' | '\u{2029}') {
                lines.push(Vec::new());
                continue;
            }
            let mut styles = 0;
            let mut shortest: Option<(usize, &str)> = None;
            let mut mention = None;
            for (s, e, kind) in valid.iter().filter(|(s, e, _)| *s <= at && at < *e) {
                match kind {
                    B => styles |= BOLD,
                    I => styles |= ITALIC,
                    S => styles |= STRIKE,
                    P => styles |= SPOILER,
                    M => styles |= MONO,
                    RangeKind::Link(url) => {
                        if let Some(href) = richtext::allowed_href(url.trim())
                            && shortest.is_none_or(|(len, _)| e - s < len)
                        {
                            shortest = Some((e - s, href));
                        }
                    }
                    RangeKind::Mention(_) | RangeKind::MentionAll => mention = Some(*kind),
                }
            }
            let (href, found) = match shortest {
                Some((_, href)) => (Some(href.to_owned()), false),
                None => (
                    bare.iter()
                        .find(|(s, e, _)| *s <= at && at < *e)
                        .and_then(|(_, _, url)| richtext::allowed_href(url))
                        .map(str::to_owned),
                    true,
                ),
            };
            let href = href.filter(|h| web(h));
            let found = found && href.is_some();
            let shown = match (ch, mention) {
                (MENTION_PLACEHOLDER, Some(RangeKind::Mention(person))) => {
                    format!("@{}", TestNames.display_name(person))
                }
                (MENTION_PLACEHOLDER, Some(_)) => "@everyone".to_owned(),
                (MENTION_PLACEHOLDER, None) => String::new(),
                ('\t', _) => "\t".to_owned(),
                (c, _) if c.is_control() => String::new(),
                (c, _) => c.to_string(),
            };
            let line = lines.last_mut().expect("a line");
            line.extend(shown.chars().map(|ch| Said {
                seen: Seen {
                    ch,
                    styles,
                    href: href.clone(),
                },
                found,
                may_lose: false,
            }));
        }
        for line in &mut lines {
            spaces_moved_out(line);
            let lose = may_lose(line);
            line.iter_mut().for_each(|c| c.may_lose = lose);
        }
        lines
    }

    /// What the fuzz's floors count of one message.
    #[derive(Default)]
    struct Tally {
        styled_lines: usize,
        links: usize,
        flanking: usize,
        may_lose_lines: usize,
        spoiler_lines: usize,
        code_lines: usize,
        mentions: usize,
        lost: usize,
        styled_bodies: usize,
        line_ends: usize,
        bare_refused: usize,
    }

    impl Tally {
        fn add(&mut self, text: &Text, written: &Written) {
            let lines = said_lines(text);
            let some = |line: &[Said], bits: u8| line.iter().any(|c| c.seen.styles & bits != 0);
            for line in &lines {
                self.styled_lines +=
                    usize::from(some(line, BOLD | ITALIC | STRIKE | SPOILER | MONO));
                self.spoiler_lines += usize::from(some(line, SPOILER));
                self.code_lines += usize::from(some(line, MONO));
                self.may_lose_lines += usize::from(line.first().is_some_and(|c| c.may_lose));
                self.links += line
                    .chunk_by(|a, b| a.seen.href == b.seen.href)
                    .filter(|piece| piece[0].seen.href.is_some())
                    .count();
                self.flanking += flanking_cases(line);
            }
            self.line_ends += lines.len() - 1;
            self.mentions += text.shown_mentions().len();
            self.lost += written.lost_styles as usize;
            self.styled_bodies += usize::from(
                lines
                    .iter()
                    .any(|line| some(line, BOLD | ITALIC | STRIKE | SPOILER | MONO)),
            );
            self.bare_refused += usize::from(
                [r"http\://", r"https\://", r"ftp\://", r"www\."]
                    .iter()
                    .any(|form| written.text.to_ascii_lowercase().contains(form)),
            );
        }
    }

    /// The edges of a style where punctuation stands inside and a letter outside: what W3 is for.
    fn flanking_cases(line: &[Said]) -> usize {
        let punct = |c: char| !c.is_alphanumeric() && !c.is_whitespace();
        line.windows(2)
            .map(|pair| {
                let (a, b) = (&pair[0].seen, &pair[1].seen);
                [BOLD, ITALIC, STRIKE]
                    .iter()
                    .filter(|style| {
                        let (on_a, on_b) = (a.styles & **style != 0, b.styles & **style != 0);
                        (on_a && !on_b && punct(a.ch) && b.ch.is_alphanumeric())
                            || (!on_a && on_b && a.ch.is_alphanumeric() && punct(b.ch))
                    })
                    .count()
            })
            .sum()
    }

    /// The lines of a message in a row, as a reader gives them (M4: a run of empty lines is one
    /// paragraph break, and none at either end).
    fn said_flat(text: &Text) -> Vec<Said> {
        let mut out: Vec<Said> = Vec::new();
        let mut empty_before = false;
        for line in said_lines(text) {
            if line.is_empty() {
                empty_before = true;
                continue;
            }
            if !out.is_empty() {
                out.push(Said {
                    seen: Seen {
                        ch: '\n',
                        styles: if empty_before { PARAGRAPH } else { 0 },
                        href: None,
                    },
                    found: false,
                    may_lose: false,
                });
            }
            empty_before = false;
            out.extend(line);
        }
        out
    }

    /// A reader knows no spoiler: `||` is two literal bars to it. So the bars of the reading become
    /// the style when the text holds no bar of its own; when it does, they cannot be told apart, and
    /// all bars leave both sides (the source of such a text is pinned by rows).
    fn spoilers_read(want: &mut Vec<Said>, got: Vec<Seen>) -> Result<Vec<Seen>, Refused> {
        if !want.iter().any(|c| c.seen.styles & SPOILER != 0) {
            return Ok(got);
        }
        if want.iter().any(|c| c.seen.ch == '|') {
            want.retain(|c| c.seen.ch != '|');
            for c in want.iter_mut() {
                c.seen.styles &= !SPOILER;
            }
            return Ok(got.into_iter().filter(|c| c.ch != '|').collect());
        }
        let mut read = Vec::with_capacity(got.len());
        let (mut inside, mut half) = (false, false);
        for c in got {
            if c.ch == '|' {
                inside ^= half;
                half = !half;
                continue;
            }
            if half || (c.ch == '\n' && inside) {
                return Err(Refused::Spoiler(read.len()));
            }
            let spoiler = if inside { SPOILER } else { 0 };
            read.push(Seen {
                styles: c.styles | spoiler,
                ..c
            });
        }
        if half || inside {
            return Err(Refused::Spoiler(read.len()));
        }
        Ok(read)
    }

    /// RA-3: which characters of `want` the file must write as U+2060: each bidi control that is still
    /// open where a link starts or ends. Computed here from the ranges' own link runs with a fresh
    /// copy of the bubble's rule, never from the writer's cells; every other character is exact.
    fn bidi_expected(want: &[Said]) -> Vec<bool> {
        let mut turned = vec![false; want.len()];
        let mut open = OpenBidi::default();
        let mut link: Option<(&str, bool)> = None;
        for (at, c) in want.iter().enumerate() {
            let here = c.seen.href.as_deref().map(|h| (h, c.found));
            if here != link {
                for open_at in open.close_all() {
                    turned[open_at] = true;
                }
            }
            link = here;
            open.track(c.seen.ch, at);
        }
        if link.is_some() {
            for open_at in open.close_all() {
                turned[open_at] = true;
            }
        }
        turned
    }

    /// H2's judge: reads the file and compares it with what the ranges say. Text always exact; styles
    /// exact on a line where [`may_lose`] does not hold; on one where it does, a character may lack
    /// only bold or italic and gains nothing; `lost_styles` is above 0 exactly when characters differ.
    fn judge(text: &Text, written: &Written) -> Result<(), Refused> {
        let got = read(&written.text)?;
        let mut want = said_flat(text);
        let chars_said = want.len();
        let got = spoilers_read(&mut want, got)?;
        // With a text's own bars taken out, what a bar lost is not seen.
        let bars_gone = want.len() != chars_said;
        let turned = bidi_expected(&want);
        for at in 0..want.len().max(got.len()) {
            let same = match (want.get(at), got.get(at)) {
                (Some(w), Some(g)) => {
                    g.ch == if turned.get(at).copied().unwrap_or(false) {
                        '\u{2060}'
                    } else {
                        w.seen.ch
                    } && w.seen.styles & PARAGRAPH == g.styles & PARAGRAPH
                }
                _ => false,
            };
            if !same {
                return Err(Refused::Text(at));
            }
        }
        let mut differs = false;
        for (at, (w, g)) in want.iter().zip(&got).enumerate() {
            if w.seen.href != g.href {
                return Err(Refused::Link(at));
            }
            let missing = w.seen.styles & !g.styles;
            let added = g.styles & !w.seen.styles;
            let allowed = if w.may_lose { STARS } else { 0 };
            if added != 0 || missing & !allowed != 0 {
                return Err(if (added | missing) & SPOILER != 0 {
                    Refused::Spoiler(at)
                } else {
                    Refused::Style(at)
                });
            }
            differs |= missing != 0;
        }
        let unseen = bars_gone && want.iter().any(|c| c.may_lose);
        if differs != (written.lost_styles > 0) && !(unseen && written.lost_styles > 0) {
            return Err(Refused::Count);
        }
        Ok(())
    }

    /// What a viewer that links bare addresses (GFM) would take, which the reader cannot see: `http://`,
    /// `https://`, `ftp://` or `www.` standing as themselves in the source, outside a link and code.
    fn holds_a_bare_address(file: &str) -> bool {
        let mut source = file.as_bytes().to_ascii_lowercase();
        for (event, span) in Parser::new_ext(file, Options::ENABLE_STRIKETHROUGH).into_offset_iter()
        {
            if matches!(event, Event::Start(Tag::Link { .. }) | Event::Code(_)) {
                source[span].fill(b' ');
            }
        }
        [&b"http://"[..], b"https://", b"ftp://", b"www."]
            .iter()
            .any(|form| source.windows(form.len()).any(|w| w == *form))
    }

    /// `(label, body, ranges)`: a row only the judge looks at.
    type Unpinned<'a> = (&'a str, &'a str, Vec<(usize, usize, RangeKind)>);

    /// The judge on a row of a table: only its reading, never its expected file.
    #[track_caller]
    fn read_back(label: &str, text: &Text, written: &Written) {
        if let Err(why) = judge(text, written) {
            panic!("row {label:?}: the reader refuses it: {why:?}");
        }
    }

    /// Every row of the tables above is read back, by the writer's own output (the tables' helpers
    /// compare nothing else in this mode), and these beside them.
    #[test]
    fn the_parser_reads_every_row_back() {
        READ_BACK.with(|on| on.set(true));
        every_style_and_overlap();
        a_style_that_cannot_be_written_is_counted();
        markers_beside_punctuation();
        a_line_that_would_be_a_block();
        characters_that_would_act_inline();
        code_holds_its_backticks();
        links();
        a_bare_address_that_is_no_link_cannot_become_one();
        a_mention_is_the_bubbles_label();
        line_breaks();
        an_open_bidi_control_does_not_reach_a_link();
        READ_BACK.with(|on| on.set(false));
        let more: &[Unpinned<'_>] = &[
            ("after a stop", "a.b", vec![(0, 2, B)]),
            ("before a stop", "a.b", vec![(1, 2, B)]),
            ("brackets", "(a)b", vec![(0, 3, B)]),
            ("an emoji before", "😀a", vec![(4, 1, B)]),
            ("an emoji after", "a😀", vec![(0, 1, B)]),
            ("an emoji inside", "😀", vec![(0, 4, B)]),
            ("a word of a sentence", "Зустріч о 10:30", vec![(0, 14, B)]),
            ("cuts a word", "Зустріч", vec![(0, 6, B), (6, 8, I)]),
            ("right to left", "שלום עולם", vec![(0, 8, B)]),
            (
                "right to left, marked",
                "\u{200F}سلام\u{200F}.",
                vec![(3, 8, I)],
            ),
            (
                "nested after a merged opener",
                "abc",
                vec![(0, 3, I), (0, 1, B), (2, 1, B)],
            ),
            ("under a strike", "a.b", vec![(0, 2, S)]),
        ];
        for (label, body, ranges) in more {
            let message = text(body, ranges);
            read_back(label, &message, &write(&message, &TestNames));
        }
    }

    /// H2's negative controls. Each row: a message, the right file, a wrong one, and the comparison
    /// that must refuse it. The right file passing proves the refusal is the row's own.
    #[test]
    fn the_judge_refuses_what_is_wrong() {
        let u = "https://x.y";
        // (label, body, ranges, the right file, how many styles it lost, a wrong file, how many that
        // one says it lost, what refuses it)
        type Control<'a> = (
            &'a str,
            &'a str,
            Vec<(usize, usize, RangeKind)>,
            &'a str,
            u32,
            &'a str,
            u32,
            &'a str,
        );
        let table: Vec<Control<'_>> = vec![
            (
                "italic for bold",
                "a",
                vec![(0, 1, B)],
                "**a**",
                0,
                "*a*",
                0,
                "style",
            ),
            (
                "bold for italic",
                "a",
                vec![(0, 1, I)],
                "*a*",
                0,
                "**a**",
                0,
                "style",
            ),
            ("no bold", "a", vec![(0, 1, B)], "**a**", 0, "a", 0, "style"),
            (
                "no strike",
                "a",
                vec![(0, 1, S)],
                "~~a~~",
                0,
                "a",
                0,
                "style",
            ),
            ("no code", "a", vec![(0, 1, M)], "`a`", 0, "a", 0, "style"),
            ("a style added", "a", vec![], "a", 0, "**a**", 0, "style"),
            ("code added", "a", vec![], "a", 0, "`a`", 0, "style"),
            (
                "one character too few",
                "abc",
                vec![],
                "abc",
                0,
                "ac",
                0,
                "text",
            ),
            (
                "one character too many",
                "abc",
                vec![],
                "abc",
                0,
                "abcd",
                0,
                "text",
            ),
            (
                "one at the end too few",
                "abc",
                vec![],
                "abc",
                0,
                "ab",
                0,
                "text",
            ),
            ("a stray marker", "a", vec![], "a", 0, "*a", 0, "text"),
            (
                "one extra link",
                "abc",
                vec![],
                "abc",
                0,
                "[abc](<https://x.y>)",
                0,
                "link",
            ),
            (
                "a link gone",
                "a",
                vec![(0, 1, link(u))],
                "[a](<https://x.y>)",
                0,
                "a",
                0,
                "link",
            ),
            (
                "a wrong destination",
                "a",
                vec![(0, 1, link(u))],
                "[a](<https://x.y>)",
                0,
                "[a](<https://z.y>)",
                0,
                "link",
            ),
            (
                "an autolink for a refused address",
                "https://a@b.c",
                vec![],
                "https\\://a@b.c",
                0,
                "<https://a@b.c>",
                0,
                "link",
            ),
            ("an <b>", "a b", vec![], "a b", 0, "a <b>b", 0, "markup"),
            ("HTML", "<div>", vec![], "\\<div>", 0, "<div>", 0, "markup"),
            (
                "a picture",
                "a",
                vec![],
                "a",
                0,
                "![a](<https://x.y>)",
                0,
                "markup",
            ),
            ("a heading", "# a", vec![], "\\# a", 0, "# a", 0, "markup"),
            ("a list", "- a", vec![], "\\- a", 0, "- a", 0, "markup"),
            ("a quote", "> a", vec![], "\\> a", 0, "> a", 0, "markup"),
            (
                "a code block",
                "    a",
                vec![],
                "&#32;&#32;&#32;&#32;a",
                0,
                "    a",
                0,
                "markup",
            ),
            ("a rule", "---", vec![], "\\---", 0, "---", 0, "markup"),
            (
                "a soft break",
                "a\nb",
                vec![],
                "a  \nb",
                0,
                "a\nb",
                0,
                "markup",
            ),
            (
                "a paragraph for a line",
                "a\nb",
                vec![],
                "a  \nb",
                0,
                "a\n\nb",
                0,
                "text",
            ),
            (
                "a line for a paragraph",
                "a\n\nb",
                vec![],
                "a\n\nb",
                0,
                "a  \nb",
                0,
                "text",
            ),
            (
                "a line joined",
                "a\nb",
                vec![],
                "a  \nb",
                0,
                "ab",
                0,
                "text",
            ),
            // The bars of a spoiler.
            (
                "no bars",
                "a",
                vec![(0, 1, P)],
                "||a||",
                0,
                "a",
                0,
                "spoiler",
            ),
            (
                "a lone bar",
                "a",
                vec![(0, 1, P)],
                "||a||",
                0,
                "||a|",
                0,
                "spoiler",
            ),
            (
                "on the wrong character",
                "ab",
                vec![(0, 1, P)],
                "||a||b",
                0,
                "a||b||",
                0,
                "spoiler",
            ),
            (
                "not closed",
                "ab",
                vec![(0, 1, P)],
                "||a||b",
                0,
                "||ab",
                0,
                "spoiler",
            ),
            (
                "a lone bar inside",
                "ab",
                vec![(0, 2, P)],
                "||ab||",
                0,
                "||a\\|b||",
                0,
                "spoiler",
            ),
            (
                "across a line",
                "a\nb",
                vec![(0, 3, P)],
                "||a||  \n||b||",
                0,
                "||a  \nb||",
                0,
                "spoiler",
            ),
            (
                "bars with no spoiler",
                "a",
                vec![],
                "a",
                0,
                "||a||",
                0,
                "text",
            ),
            (
                "a bar too many",
                "a|b",
                vec![],
                "a\\|b",
                0,
                "a\\|\\|b",
                0,
                "text",
            ),
            // What M4 lets the judge normalise, and nothing more.
            (
                "a control kept",
                "a\u{7}b",
                vec![],
                "ab",
                0,
                "a\u{7}b",
                0,
                "text",
            ),
            ("a space lost", "a b", vec![], "a b", 0, "ab", 0, "text"),
            ("a space added", "ab", vec![], "ab", 0, "a b", 0, "text"),
            (
                "a space out of the style, inside",
                "a b",
                vec![(0, 3, B)],
                "**a b**",
                0,
                "**a** **b**",
                0,
                "style",
            ),
            (
                "a space left in the style",
                "a b",
                vec![(0, 2, B)],
                "**a** b",
                0,
                "**a&#32;**&#98;",
                0,
                "style",
            ),
            (
                "U+2060 with no link after it",
                "\u{202E}a",
                vec![],
                "\u{202E}a",
                0,
                "\u{2060}a",
                0,
                "text",
            ),
            (
                "U+2060 for a letter",
                "a https://x.y",
                vec![],
                "a <https://x.y>",
                0,
                "\u{2060} <https://x.y>",
                0,
                "text",
            ),
            // The count (H2): what a line may lose, and that it says so.
            (
                "counted, nothing lost",
                "a",
                vec![(0, 1, B)],
                "**a**",
                0,
                "**a**",
                1,
                "count",
            ),
            (
                "a crossing lost, not counted",
                "abcdefgh",
                vec![(0, 5, B), (3, 5, I)],
                "**abc*de***fgh",
                1,
                "**abc*de***fgh",
                0,
                "count",
            ),
            (
                "a crossing counted, nothing lost",
                "ab",
                vec![(0, 2, B), (0, 2, I)],
                "***ab***",
                0,
                "***ab***",
                1,
                "count",
            ),
            (
                "lost where the line may lose nothing",
                "abc",
                vec![(0, 3, B), (1, 1, I)],
                "**a*b*c**",
                0,
                "a*b*c",
                1,
                "style",
            ),
            (
                "strike lost on a line that may lose",
                "ab",
                vec![(0, 1, B), (1, 1, I), (0, 2, S)],
                "~~**a**b~~",
                1,
                "**a**b",
                1,
                "style",
            ),
            (
                "code lost on a line that may lose",
                "ab",
                vec![(0, 1, B), (1, 1, I), (0, 2, M)],
                "**`a`**`b`",
                1,
                "**a**b",
                1,
                "style",
            ),
            (
                "gained on a line that may lose",
                "ab",
                vec![(0, 1, B), (1, 1, I)],
                "**a**b",
                1,
                "**ab**",
                1,
                "style",
            ),
            // Another line's may_lose does not reach this one.
            (
                "lost on the other line",
                "ab\nc",
                vec![(0, 1, B), (1, 1, I), (3, 1, B)],
                "**a**b  \n**c**",
                1,
                "**a**b  \nc",
                2,
                "style",
            ),
        ];
        for (label, body, ranges, right, right_lost, wrong, wrong_lost, by) in &table {
            let message = text(body, ranges);
            let file = |file: &str, lost: u32| Written {
                text: format!("{file}\n"),
                lost_styles: lost,
            };
            assert_eq!(
                judge(&message, &file(right, *right_lost)),
                Ok(()),
                "row {label:?}: the right file is refused"
            );
            match judge(&message, &file(wrong, *wrong_lost)) {
                Err(why) if why.class() == *by => {}
                other => panic!("row {label:?}: {other:?}, wanted a refusal by {by}"),
            }
        }
    }

    /// L7, with its own small judge: the reader has no GFM bare addresses, so it cannot see one.
    #[test]
    fn a_refused_address_stays_text() {
        let site = RangeKind::Mention(user("site"));
        let table: &[Unpinned<'_>] = &[
            ("a user name", "https://bank.example@evil.example", vec![]),
            ("upper case", "HTTP://a@b.c", vec![]),
            ("mixed case", "hTTps://a@b.c", vec![]),
            ("glued to a word", "xhttp://a@b.c", vec![]),
            ("ftp", "ftp://a.b", vec![]),
            ("www", "www.example.invalid", vec![]),
            ("upper www", "WWW.example.invalid", vec![]),
            ("in a sentence", "see www.example.invalid, ok", vec![]),
            ("a mention's label", "\u{FFFC}", vec![(0, 3, site.clone())]),
            (
                "a bold mention",
                "\u{FFFC}",
                vec![(0, 3, site.clone()), (0, 3, B)],
            ),
            ("under a style", "https://a@b.c", vec![(0, 13, I)]),
            ("under a strike", "www.example.invalid", vec![(0, 19, S)]),
            (
                "a link that was refused",
                "www.x",
                vec![(0, 5, link("javascript:a"))],
            ),
            // The bubble makes no link where code or a link touches: nor does the file.
            ("code on a part", "https://a.b", vec![(0, 5, M)]),
            (
                "a link range on a part",
                "https://a.b",
                vec![(0, 5, link("https://x.y"))],
            ),
        ];
        for (label, body, ranges) in table {
            let message = text(body, ranges);
            let written = write(&message, &TestNames);
            read_back(label, &message, &written);
            assert!(
                !holds_a_bare_address(&written.text),
                "row {label:?}: a viewer would link it"
            );
        }
        // A link and code are no bare address; what stands as itself is.
        for file in [
            "<https://x.y>",
            "[https://x.y](<https://x.y>)",
            "`https://x.y`",
            "`www.x.y`",
            "https\\://x.y",
            "www\\.x.y",
            "http: //x",
        ] {
            assert!(!holds_a_bare_address(file), "a form that links nothing");
        }
        for file in [
            "https://x.y",
            "HTTP://x.y",
            "ftp://x",
            "www.x.y",
            "**www.x.y**",
        ] {
            assert!(holds_a_bare_address(file), "a form a viewer links");
        }
    }

    /// One generated message. What a failure prints of it is its size.
    #[derive(Clone)]
    struct Case(Text);

    impl std::fmt::Debug for Case {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                f,
                "a body of {} bytes with {} ranges",
                self.0.body.len(),
                self.0.ranges.len()
            )
        }
    }

    /// The lead's model: one line, rich in markers.
    const MODEL: &[&str] = &[
        "a", "b", "я", ".", ".", "(", ")", "😀", " ", " ", "*", "_", "`", "[", "]", "|", "~", "&",
        "<", ">", "\\", "1",
    ];
    /// What people write.
    const WORDS: &[&str] = &["a", "b", "c", "я", "ї", " ", " ", ",", "."];
    /// Several lines, what starts a block, what the bubble drops (M4).
    const LINES: &[&str] = &[
        "a", "b", ".", "😀", " ", " ", "\u{A0}", "\n", "\n", "*", "_", "`", "#", "-", "+", "=",
        ">", "1", ")", "\t", "\u{2028}", "\u{2029}", "~", "<", "&", "\u{7}", "\r", "\u{C}",
        "\u{85}", "\u{FFFC}",
    ];
    /// What the text holds by itself, and what the bubble refuses.
    const FOUND: &[&str] = &[
        "a",
        " ",
        " ",
        ".",
        "(",
        "*",
        "\n",
        "😀",
        "https://x.y",
        "example.org",
        "http://a.b/c_d",
        "HTTPS://X.Y/?a=1&b=2",
        "https://x.y/a&copy;b",
        "https://x.y/a\\b",
        "https://bank.example@evil.example",
        "www.example.invalid",
        "HTTP://a@b.c",
        "ftp://a.b",
        "a@example.org",
    ];
    /// What acts inline, in pieces that can spell a reference, a link or an address.
    const INLINE: &[&str] = &[
        "a", "b", "1", ".", "!", "[", "]", "(", ")", "<", ">", ":", "/", "_", "\\", "&", "#", ";",
        "amp", "copy", "x2", "http", "www", "://", "|", " ",
    ];
    /// Other scripts, marks, spaces and symbols beside a marker.
    const SCRIPTS: &[&str] = &[
        "Зустріч",
        "о",
        "10:30",
        "вул.",
        "й",
        "שלום",
        "سلام",
        " ",
        " ",
        "\u{200F}",
        "\u{202E}",
        "\u{2067}",
        "\u{2069}",
        "\u{202C}",
        "\u{200B}",
        "\u{200D}",
        "\u{2060}",
        "\u{FEFF}",
        "\u{FE0F}",
        "\u{A0}",
        "\u{2002}",
        "\u{3000}",
        "👍🏽",
        "Ⓐ",
        "_",
        // RA-1: two `_` between symbol-letters and letters.
        "Ⓐ_b_Ⓒ",
        "€",
        "«",
        "»",
        "。",
        "—",
        "https://x.y",
    ];
    /// RA-3: bidi controls opened and closed around several found addresses, so that the judge's own
    /// run of the bubble's rule meets controls open at the start and at the end of a link, and
    /// links that follow one another.
    const BIDI_LINKS: &[&str] = &[
        "\u{202E}",
        "\u{2067}",
        "\u{202C}",
        "\u{2069}",
        "https://x.y",
        "https://x.z",
        "a",
        " ",
        " ",
        "\n",
    ];
    /// Mentions: a lone placeholder is dropped.
    const MENTIONS: &[&str] = &["\u{FFFC}", "\u{FFFC}", "a", " ", ".", "*", "\n", "😀"];

    fn fuzz_case() -> BoxedStrategy<Case> {
        let pieces = |alphabet: &'static [&'static str], most: usize| {
            proptest::collection::vec(proptest::sample::select(alphabet), 1..=most)
                .prop_map(|p| p.concat())
                .boxed()
        };
        let body = prop_oneof![
            4 => pieces(MODEL, 10),
            2 => pieces(WORDS, 12),
            3 => pieces(LINES, 16),
            2 => pieces(FOUND, 8),
            2 => pieces(INLINE, 12),
            2 => pieces(SCRIPTS, 10),
            2 => pieces(BIDI_LINKS, 10),
            1 => pieces(MENTIONS, 8),
        ]
        .boxed();
        // H3: an address that holds what its forms must escape.
        let hostile = proptest::collection::vec(
            proptest::sample::select(
                &[
                    ">", "<", "\\", "]", "(", ")", "&", ";", "x", "&copy;", "&#35;", "_", "*", "|",
                    "`",
                ][..],
            ),
            0..5,
        )
        .prop_map(|p| format!("https://a.b/{}", p.concat()))
        .boxed();
        let url = prop_oneof![
            4 => hostile,
            2 => Just("https://x.y".to_owned()),
            1 => Just("HTTP://x.y".to_owned()),
            1 => Just(" https://x.y ".to_owned()),
            1 => Just("https://a.b/](https://evil".to_owned()),
            1 => Just("https://пример.рф/ї".to_owned()),
            1 => Just("sgnl://signal.group/x".to_owned()),
            1 => Just("javascript:alert(1)".to_owned()),
            1 => Just("https://bank.example@evil.example".to_owned()),
        ]
        .boxed();
        let kind = prop_oneof![
            6 => Just(B),
            6 => Just(I),
            4 => Just(S),
            3 => Just(M),
            2 => Just(P),
            3 => url.prop_map(RangeKind::Link),
        ]
        .boxed();
        let ranges = proptest::collection::vec((0..1_000usize, 0..1_000usize, kind), 0..=5).boxed();
        let people = proptest::collection::vec(0..5usize, 4);
        (body, ranges, people)
            .prop_map(|(body, picked, people)| {
                let bounds: Vec<usize> = body
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain([body.len()])
                    .collect();
                let chars = bounds.len() - 1;
                let mut ranges: Vec<TextRange> = picked
                    .into_iter()
                    .map(|(a, b, kind)| {
                        let from = a % chars;
                        let to = from + 1 + b % (chars - from);
                        TextRange {
                            start: bounds[from] as u32,
                            len: (bounds[to] - bounds[from]) as u32,
                            kind,
                        }
                    })
                    .collect();
                let placeholders = body
                    .char_indices()
                    .filter(|(_, c)| *c == MENTION_PLACEHOLDER);
                for (i, (at, _)) in placeholders.enumerate() {
                    let kind = match people[i % people.len()] {
                        0 => continue,
                        1 => RangeKind::Mention(user("olena")),
                        2 => RangeKind::Mention(user("stars")),
                        3 => RangeKind::Mention(user("site")),
                        _ => RangeKind::MentionAll,
                    };
                    ranges.push(TextRange {
                        start: at as u32,
                        len: MENTION_PLACEHOLDER.len_utf8() as u32,
                        kind,
                    });
                }
                Case(Text { body, ranges })
            })
            .boxed()
    }

    /// H2: three fixed seeds, 5,000 bodies each or `PROPTEST_CASES` if larger, so it cannot flap in
    /// ci. Text exact always; styles exact unless the judge's own `may_lose` holds; no bare address;
    /// floors, because a generator that makes nothing proves nothing; the rate of lost styles bound.
    #[test]
    fn fuzz_any_text_reads_back() {
        let cases = Config::default().cases.max(5_000);
        let config = Config {
            cases,
            failure_persistence: None,
            ..Config::default()
        };
        // The floors are per seed, for 5,000 bodies; a wide run has more of everything.
        for seed in [7u8, 11, 13] {
            let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[seed; 32]);
            let mut runner = TestRunner::new_with_rng(config.clone(), rng);
            let tally = std::cell::RefCell::new(Tally::default());
            let outcome = runner.run(&fuzz_case(), |Case(message)| {
                let written = write(&message, &TestNames);
                if let Err(why) = judge(&message, &written) {
                    return Err(TestCaseError::fail(format!("{why:?}")));
                }
                if holds_a_bare_address(&written.text) {
                    return Err(TestCaseError::fail("a viewer would link a bare address"));
                }
                tally.borrow_mut().add(&message, &written);
                Ok(())
            });
            if let Err(failed) = outcome {
                panic!("seed {seed}: {failed}");
            }
            let tally = tally.into_inner();
            let rate = tally.lost as f64 / tally.styled_bodies.max(1) as f64;
            eprintln!(
                "fuzz seed {seed}: {cases} bodies; {} styled, {} styles lost ({:.2} %); {} styled lines, {} links, {} flanking cases, {} may_lose lines, {} spoiler lines, {} code lines, {} mentions, {} line ends, {} refused addresses",
                tally.styled_bodies,
                tally.lost,
                rate * 100.0,
                tally.styled_lines,
                tally.links,
                tally.flanking,
                tally.may_lose_lines,
                tally.spoiler_lines,
                tally.code_lines,
                tally.mentions,
                tally.line_ends,
                tally.bare_refused,
            );
            assert!(
                rate <= 0.06,
                "seed {seed}: {:.2} % of styled bodies lost a style",
                rate * 100.0
            );
            // (Over the three seeds at 5,000 bodies, the lowest: 4,089 styled lines, 1,326 links, 1,075
            // flanking cases, 737 may_lose lines, 871 spoiler lines, 1,209 code lines, 493 mentions,
            // 1,117 line ends, 356 refused addresses; the floors are a third of the lowest, and H2's
            // numbers below that: 1,000, 200, 200, 100.)
            let floors: [(&str, usize, usize); 9] = [
                ("styled lines", tally.styled_lines, 1_363),
                ("links", tally.links, 442),
                ("flanking cases", tally.flanking, 358),
                ("may_lose lines", tally.may_lose_lines, 245),
                ("spoiler lines", tally.spoiler_lines, 290),
                ("code lines", tally.code_lines, 403),
                ("mentions", tally.mentions, 164),
                ("line ends", tally.line_ends, 372),
                ("refused addresses", tally.bare_refused, 118),
            ];
            for (what, seen, floor) in floors {
                assert!(seen >= floor, "seed {seed}: only {seen} {what}");
            }
        }
    }

    // ---- the selection's transcript (M2c) ----

    fn ms(day: i64, h: i64, min: i64) -> i64 {
        // 2026-01-01 00:00 UTC plus the given day, hour and minute.
        1_767_225_600_000 + day * 86_400_000 + h * 3_600_000 + min * 60_000
    }

    fn msg(id: i64, author: &str, sent_at: i64, blocks: Vec<Block>) -> MessageRow {
        use crate::timeline::RowKey;
        let mut r = MessageRow::marker(
            RowKey::Message(MessageId(id)),
            RowKind::Message,
            String::new(),
        );
        r.author = author.into();
        r.sent_at = sent_at;
        r.blocks = blocks;
        r
    }

    fn rich(plain: &str) -> Block {
        Block::Text(crate::richtext::RichText {
            plain: plain.into(),
            ..crate::richtext::RichText::default()
        })
    }

    fn file(name: &str) -> Block {
        Block::File(crate::timeline::FileBlock {
            name: name.into(),
            ..crate::timeline::FileBlock::default()
        })
    }

    fn quote(author: &str, text: &str) -> Block {
        Block::Quote(crate::timeline::QuoteBlock {
            author: author.into(),
            text: text.into(),
            ..crate::timeline::QuoteBlock::default()
        })
    }

    fn transcript(
        rows: &[MessageRow],
        texts: &HashMap<MessageId, &Text>,
        offset_s: i32,
    ) -> Written {
        transcript_noted(rows, texts, &HashMap::new(), offset_s)
    }

    fn transcript_noted(
        rows: &[MessageRow],
        texts: &HashMap<MessageId, &Text>,
        notes: &HashMap<MessageId, Note>,
        offset_s: i32,
    ) -> Written {
        let cal = crate::time::FixedOffset(offset_s);
        let time = TimeContext::new(ms(9, 0, 0), &cal);
        write_selection(rows, texts, notes, &crate::names::NameMap::new(), &time)
    }

    /// What the writer did not write must not appear: a link, a picture, HTML.
    fn assert_no_foreign_markup(file: &str) {
        for e in Parser::new_ext(file, Options::ENABLE_STRIKETHROUGH) {
            assert!(
                !matches!(
                    e,
                    Event::Start(Tag::Link { .. } | Tag::Image { .. })
                        | Event::Html(_)
                        | Event::InlineHtml(_)
                ),
                "foreign markup {e:?} in {file:?}"
            );
        }
        assert!(!holds_a_bare_address(file), "a bare address in {file:?}");
    }

    #[test]
    fn a_transcript_has_date_lines_headers_quotes_files_notices_and_placeholders() {
        use crate::timeline::{ImageBlock, RowKey};
        use kourier_model::AttachmentKind;
        let seven = Text {
            body: "We fly at seven".into(),
            ranges: vec![TextRange {
                start: 10,
                len: 5,
                kind: RangeKind::Bold,
            }],
        };
        let one = msg(
            1,
            "Ari",
            ms(0, 18, 30),
            vec![rich("We fly at seven"), file("IMG_1234.jpg")],
        );
        let two = msg(
            2,
            "Bob",
            ms(0, 18, 31),
            vec![quote("Ari", "We fly at seven"), rich("ok")],
        );
        let mut note = MessageRow::marker(
            RowKey::Message(MessageId(3)),
            RowKind::System,
            "Bob joined".into(),
        );
        note.sent_at = ms(0, 19, 0);
        let pics = msg(
            4,
            "Ari",
            ms(1, 8, 5),
            vec![
                Block::Image(ImageBlock {
                    kind: AttachmentKind::Image,
                    ..ImageBlock::default()
                }),
                Block::Image(ImageBlock {
                    sticker: true,
                    ..ImageBlock::default()
                }),
            ],
        );
        let mut gone = msg(
            5,
            "Bob",
            ms(1, 8, 6),
            vec![Block::Placeholder(crate::preview::Summary {
                text: "This message was deleted".into(),
                icon: String::new(),
            })],
        );
        gone.deleted = true;
        // Newest first, with the rows a transcript ignores.
        let rows = vec![
            gone,
            pics,
            MessageRow::marker(RowKey::Date(1), RowKind::DateHeader, "Today".into()),
            note,
            two,
            MessageRow::marker(RowKey::Loading, RowKind::Loading, String::new()),
            one,
        ];
        let mut texts = HashMap::new();
        texts.insert(MessageId(1), &seven);
        let w = transcript(&rows, &texts, 0);
        let want = [
            "## 1 January 2026",
            "",
            "### **Ari**, 18:30",
            "We fly at **seven**  ",
            "\\[IMG_1234.jpg]",
            "",
            "### **Bob**, 18:31",
            "> Ari: We fly at seven",
            "",
            "ok",
            "",
            "### *Bob joined*, 19:00",
            "",
            "## 2 January 2026",
            "",
            "### **Ari**, 08:05",
            "\\[Photo]  ",
            "\\[Sticker]",
            "",
            "### **Bob**, 08:06",
            "*This message was deleted*",
            "",
        ]
        .join("\n");
        assert_eq!(w.text, want);
        assert_eq!(w.lost_styles, 0);
        assert_no_foreign_markup(&w.text);

        // The oracle: two level-2 headings (the days), five level-3 ones (the headers), one block
        // quote, the bold names and the text's own bold.
        let mut headings = 0;
        let mut headers = 0;
        let mut quotes = 0;
        let mut strong = Vec::new();
        let mut in_strong = false;
        for e in Parser::new_ext(&w.text, Options::ENABLE_STRIKETHROUGH) {
            match e {
                Event::Start(Tag::Heading {
                    level: pulldown_cmark::HeadingLevel::H2,
                    ..
                }) => headings += 1,
                Event::Start(Tag::Heading {
                    level: pulldown_cmark::HeadingLevel::H3,
                    ..
                }) => headers += 1,
                Event::Start(Tag::BlockQuote(_)) => quotes += 1,
                Event::Start(Tag::Strong) => in_strong = true,
                Event::End(TagEnd::Strong) => in_strong = false,
                Event::Text(t) if in_strong => strong.push(t.to_string()),
                _ => {}
            }
        }
        assert_eq!((headings, headers, quotes), (2, 5, 1));
        assert_eq!(strong, ["Ari", "seven", "Bob", "Ari", "Bob"]);
    }

    #[test]
    fn a_day_change_is_the_local_one() {
        // 21:30 and 23:30 UTC are one local day at +0 h; at +2 h the second is 01:30 of the next day.
        let a = msg(1, "Ari", ms(0, 21, 30), vec![rich("a")]);
        let b = msg(2, "Ari", ms(0, 23, 30), vec![rich("b")]);
        let rows = vec![b, a];
        let t = HashMap::new();
        let same = transcript(&rows, &t, 0);
        let days = |t: &str| t.lines().filter(|l| l.starts_with("## ")).count();
        assert_eq!(days(&same.text), 1, "{}", same.text);
        let two = transcript(&rows, &t, 2 * 3600);
        assert_eq!(days(&two.text), 2, "{}", two.text);
        assert!(two.text.contains("## 2 January 2026"), "{}", two.text);
    }

    #[test]
    fn nothing_to_write_writes_nothing() {
        use crate::timeline::RowKey;
        let rows = vec![MessageRow::marker(
            RowKey::Loading,
            RowKind::Loading,
            String::new(),
        )];
        let w = transcript(&rows, &HashMap::new(), 0);
        assert!(w.text.is_empty());
        assert!(transcript(&[], &HashMap::new(), 0).text.is_empty());
    }

    #[test]
    fn hostile_names_quotes_files_and_notices_add_no_markup() {
        use crate::timeline::RowKey;
        let nasty = "Ari*x_ [y](z) <b>x</b> https://evil.example/a \u{202e}# 1. > ![i](u)";
        let one = msg(
            1,
            nasty,
            ms(0, 10, 0),
            vec![quote(nasty, nasty), rich("fine"), file(nasty)],
        );
        let mut note = MessageRow::marker(
            RowKey::Message(MessageId(2)),
            RowKind::System,
            format!("{nasty}\n# line two"),
        );
        note.sent_at = ms(0, 10, 1);
        // The message's own text may hold an address (the writer links it, as the one-message file does):
        // this one holds none, so a link anywhere in the file would be foreign.
        let own = nasty.replace("https://evil.example/a", "evil");
        let hostile_text = Text::plain(format!("{own}\n{own}"));
        let mut texts = HashMap::new();
        texts.insert(MessageId(1), &hostile_text);
        let w = transcript(&[note, one], &texts, 0);
        assert_no_foreign_markup(&w.text);
        // The quote is one block quote of one line, and no line of the file is a heading but the date
        // and the two headers.
        let mut quotes = 0;
        let mut headings = Vec::new();
        let mut lists = 0;
        for e in Parser::new_ext(&w.text, Options::ENABLE_STRIKETHROUGH) {
            match e {
                Event::Start(Tag::BlockQuote(_)) => quotes += 1,
                Event::Start(Tag::Heading { level, .. }) => headings.push(level as u8),
                Event::Start(Tag::List(_)) => lists += 1,
                _ => {}
            }
        }
        assert_eq!((quotes, lists), (1, 0), "{}", w.text);
        assert_eq!(headings, [2, 3, 3], "{}", w.text);
        // The shown name is one line: its bold run holds the name's words and no more.
        let header = w
            .text
            .lines()
            .find(|l| l.starts_with("### **"))
            .unwrap_or("");
        assert!(header.ends_with(", 10:00"), "{header}");
    }

    #[test]
    fn a_selected_text_is_written_as_the_one_message_file_writes_it() {
        let styled = Text {
            body: "a b *c* d".into(),
            ranges: vec![TextRange {
                start: 0,
                len: 1,
                kind: RangeKind::Italic,
            }],
        };
        let one = msg(1, "Ari", ms(0, 10, 0), vec![rich("shown")]);
        let mut texts = HashMap::new();
        texts.insert(MessageId(1), &styled);
        let w = transcript(&[one], &texts, 0);
        let single = write(&styled, &crate::names::NameMap::new());
        assert!(w.text.contains(single.text.trim_end()), "{}", w.text);
        assert!(!w.text.contains("shown"));
        assert_eq!(w.lost_styles, single.lost_styles);
    }

    /// M3: a bidi control still open at the end of a name, a quote's author or a notice becomes U+2060,
    /// as RA-2 does where a link ends, so it cannot reorder the clock or the quoted words after it.
    #[test]
    fn a_bidi_control_open_at_the_end_of_a_name_is_closed() {
        use crate::timeline::RowKey;
        let one = msg(
            1,
            "Ann\u{202E}",
            ms(0, 10, 0),
            vec![quote("Bob\u{202E}", "we land at 9"), rich("ok")],
        );
        let mut note = MessageRow::marker(
            RowKey::Message(MessageId(2)),
            RowKind::System,
            "Eve\u{202E}".into(),
        );
        note.sent_at = ms(0, 10, 1);
        let w = transcript(&[note, one], &HashMap::new(), 0);
        assert!(
            w.text.contains("### **Ann\u{2060}**, 10:00\n"),
            "{:?}",
            w.text
        );
        assert!(
            w.text.contains("> Bob\u{2060}: we land at 9\n"),
            "{:?}",
            w.text
        );
        assert!(
            w.text.contains("### *Eve\u{2060}*, 10:01\n"),
            "{:?}",
            w.text
        );
        assert!(!w.text.contains('\u{202E}'), "{:?}", w.text);
        // A pair that closes inside the name stays as sent.
        let pair = msg(3, "A\u{202E}b\u{202C}", ms(0, 10, 2), vec![rich("x")]);
        let w = transcript(&[pair], &HashMap::new(), 0);
        assert!(
            w.text.contains("### **A\u{202E}b\u{202C}**, 10:02\n"),
            "{:?}",
            w.text
        );
    }

    /// L8: `$` is written `\$` (GitHub reads `$…$` as math), in the transcript's lines and in a message's
    /// text; a reader still sees the `$`.
    #[test]
    fn a_dollar_sign_is_escaped() {
        let own = Text::plain("pay $5/$10 now");
        let one = msg(1, "Ar$i", ms(0, 10, 0), vec![rich("shown")]);
        let mut texts = HashMap::new();
        texts.insert(MessageId(1), &own);
        let w = transcript(&[one], &texts, 0);
        assert!(w.text.contains("### **Ar\\$i**, 10:00\n"), "{:?}", w.text);
        assert!(w.text.contains("pay \\$5/\\$10 now"), "{:?}", w.text);
        let one_file = write(&own, &crate::names::NameMap::new());
        assert_eq!(one_file.text, "pay \\$5/\\$10 now\n");
        let mut seen = String::new();
        for e in Parser::new_ext(&one_file.text, Options::ENABLE_STRIKETHROUGH) {
            if let Event::Text(t) = e {
                seen.push_str(&t);
            }
        }
        assert_eq!(seen, "pay $5/$10 now");
    }

    /// H1: a view-once message's caption never reaches the file; its header stays and one italic
    /// line, the timeline's own words for it, says what it was. L7: the cut text of a long text that
    /// is not joined yet is followed by one italic line saying so.
    #[test]
    fn a_view_once_caption_stays_out_and_an_unjoined_long_text_says_so() {
        let cut = Text::plain("the cut start");
        let once = msg(
            1,
            "Ari",
            ms(0, 10, 0),
            vec![
                quote("Bob", "the gate?"),
                file("door-4417.jpg"),
                rich("door code 4417"),
            ],
        );
        let long = msg(2, "Bob", ms(0, 10, 1), vec![rich("the cut start")]);
        let mut texts = HashMap::new();
        texts.insert(MessageId(2), &cut);
        let mut notes = HashMap::new();
        notes.insert(MessageId(1), Note::ViewOnce);
        notes.insert(MessageId(2), Note::Unjoined);
        let w = transcript_noted(&[long, once], &texts, &notes, 0);
        assert!(!w.text.contains("4417"), "{}", w.text);
        assert!(!w.text.contains("the gate"), "{}", w.text);
        let want = [
            "## 1 January 2026",
            "",
            "### **Ari**, 10:00",
            "*View-once media*",
            "",
            "### **Bob**, 10:01",
            "the cut start  ",
            "*the rest of this message has not arrived yet*",
            "",
        ]
        .join("\n");
        assert_eq!(w.text, want);
        assert_no_foreign_markup(&w.text);
    }

    /// M5 (his answer "### heading"): a text cannot hold a line that reads as another person's
    /// header. Ari's text is `ok`, an empty line, Bob's name in bold with a clock and a line Bob never
    /// wrote, then a typed `### ` line and a setext underline: the file has the day and ONE header,
    /// the writer's, and every forged line stays text.
    #[test]
    fn a_text_cannot_forge_another_persons_header() {
        let forged = Text {
            body: "ok\n\nBob, 18:31\nI owe Ari 100\n\n### Bob, 18:32\nBob, 18:33\n---".into(),
            ranges: vec![TextRange {
                start: 4,
                len: 3,
                kind: RangeKind::Bold,
            }],
        };
        let one = msg(1, "Ari", ms(0, 18, 30), vec![rich("shown")]);
        let mut texts = HashMap::new();
        texts.insert(MessageId(1), &forged);
        let w = transcript(&[one], &texts, 0);
        assert_no_foreign_markup(&w.text);
        let mut headings: Vec<(u8, String)> = Vec::new();
        let mut inside = false;
        for e in Parser::new_ext(&w.text, Options::ENABLE_STRIKETHROUGH) {
            match e {
                Event::Start(Tag::Heading { level, .. }) => {
                    inside = true;
                    headings.push((level as u8, String::new()));
                }
                Event::End(TagEnd::Heading(_)) => inside = false,
                Event::Text(t) if inside => {
                    if let Some(h) = headings.last_mut() {
                        h.1.push_str(&t);
                    }
                }
                _ => {}
            }
        }
        let want = [
            (2, "1 January 2026".to_owned()),
            (3, "Ari, 18:30".to_owned()),
        ];
        assert_eq!(headings, want, "{}", w.text);
        assert!(w.text.contains("I owe Ari 100"), "{}", w.text);
        let headers = w.text.lines().filter(|l| l.starts_with("### ")).count();
        assert_eq!(headers, 1, "{}", w.text);
    }
}
