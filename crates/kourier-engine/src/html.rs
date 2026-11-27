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
    let mut out = Runs::default();
    let mut style = Style::default();
    let mut links: Vec<(Option<String>, bool)> = Vec::new();
    let html = rt.html.as_str();
    let mut pos16: u32 = 0;
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        match c {
            '<' => {
                let Some(end) = rest.find('>') else {
                    // Not ours: keep it as text.
                    out.push_str(rest, &style, &mut pos16, rt);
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
                    "br/" | "br" | "br /" => out.push_str("\n", &style, &mut pos16, rt),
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
                out.push_str(&text, &style, &mut pos16, rt);
                rest = &rest[used..];
            }
            _ => {
                let next = rest.find(['<', '&']).unwrap_or(rest.len());
                out.push_str(&rest[..next], &style, &mut pos16, rt);
                rest = &rest[next..];
            }
        }
    }
    out.0
}

#[derive(Default)]
struct Runs(Vec<Span>);

impl Runs {
    /// Appends `text` char by char: a spoiler border may fall inside it.
    fn push_str(&mut self, text: &str, style: &Style, pos16: &mut u32, rt: &RichText) {
        for c in text.chars() {
            let spoiler = rt
                .spoilers
                .iter()
                .any(|s| *pos16 >= s.start && *pos16 < s.start + s.len);
            *pos16 += c.len_utf16() as u32;
            let span = Span {
                text: String::new(),
                b: style.b > 0,
                i: style.i > 0,
                s: style.s > 0,
                code: style.code > 0,
                // A link under a spoiler does not open while it is hidden; it is no link here.
                link: if spoiler { None } else { style.link.clone() },
                mention: style.mention,
                spoiler,
            };
            match self.0.last_mut() {
                Some(last) if same_style(last, &span) => last.text.push(c),
                _ => {
                    let mut span = span;
                    span.text.push(c);
                    self.0.push(span);
                }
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
    let Some(end) = s[..s.len().min(12)].find(';') else {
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

/// The blocks of a message text: text runs, with every fenced code block (a line that starts
/// with ```` ``` ```` up to the next such line, or the end) as a block of its own.
pub fn text_blocks(rt: &RichText) -> Vec<Block> {
    let runs = spans(rt);
    // Lines of runs.
    let mut lines: Vec<Vec<Span>> = vec![Vec::new()];
    for span in runs {
        let mut parts = span.text.split('\n').peekable();
        while let Some(part) = parts.next() {
            if !part.is_empty() {
                let mut piece = span.clone();
                piece.text = part.to_owned();
                lines.last_mut().expect("a line").push(piece);
            }
            if parts.peek().is_some() {
                lines.push(Vec::new());
            }
        }
    }
    let line_text = |l: &[Span]| l.iter().map(|s| s.text.as_str()).collect::<String>();
    let mut blocks = Vec::new();
    let mut text: Vec<Vec<Span>> = Vec::new();
    let mut code: Option<(String, Vec<String>)> = None;
    let flush_text = |text: &mut Vec<Vec<Span>>, blocks: &mut Vec<Block>| {
        // Blank lines around a code block belong to neither side.
        while text.first().is_some_and(|l| line_text(l).trim().is_empty()) {
            text.remove(0);
        }
        while text.last().is_some_and(|l| line_text(l).trim().is_empty()) {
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
    for line in lines {
        let t = line_text(&line);
        let trimmed = t.trim();
        match &mut code {
            Some((lang, body)) => {
                if trimmed == "```" {
                    blocks.push(Block::Code {
                        lang: std::mem::take(lang),
                        code: body.join("\n"),
                    });
                    code = None;
                } else if let Some(last) = trimmed.strip_suffix("```")
                    && !trimmed.starts_with("```")
                {
                    // `code` ``` on the closing line.
                    body.push(last.trim_end().to_owned());
                    blocks.push(Block::Code {
                        lang: std::mem::take(lang),
                        code: body.join("\n"),
                    });
                    code = None;
                } else {
                    body.push(t);
                }
            }
            None => {
                if let Some(after) = trimmed.strip_prefix("```") {
                    flush_text(&mut text, &mut blocks);
                    // ```one line``` is a block of one line.
                    if let Some(inner) = after.strip_suffix("```")
                        && !inner.is_empty()
                    {
                        blocks.push(Block::Code {
                            lang: String::new(),
                            code: inner.to_owned(),
                        });
                    } else if after
                        .chars()
                        .all(|c| c.is_alphanumeric() || "+-_#.".contains(c))
                    {
                        code = Some((after.to_owned(), Vec::new()));
                    } else {
                        // ```code on the opening line
                        code = Some((String::new(), vec![after.to_owned()]));
                    }
                } else {
                    text.push(line);
                }
            }
        }
    }
    if let Some((lang, body)) = code {
        blocks.push(Block::Code {
            lang,
            code: body.join("\n"),
        });
    }
    flush_text(&mut text, &mut blocks);
    if rt.more
        && let Some(Block::Text { more, .. }) = blocks.last_mut()
    {
        *more = true;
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
}
