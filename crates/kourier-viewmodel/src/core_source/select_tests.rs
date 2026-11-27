//! `CoreSource`: Copy as Text of the selection mode against the simulated core of
//! [`super::tests`]: the by-id query, and the text built from the rows the timeline maps.

use kourier_core::facade::{CoreError, Query, QueryData, TimelinePage, UiEvent};
use kourier_model::{ConversationId, MessageId};

use super::tests::{NOW, Store, message, result, settle, source, take_queries};
use super::*;
use crate::source::UiSource;

#[test]
fn copy_as_text_asks_the_core_for_the_messages_and_copies_their_text() {
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5)]);
    src.reload();
    src.open_conversation(Some(ConversationId(1)));
    settle(&mut src, &sent, &store);
    let ids = vec![MessageId(100_003), MessageId(100_001)];
    let ch = src.copy_selected(ConversationId(1), ids.clone());
    assert!(!ch.copy, "the answer comes with the core's");
    let queries = take_queries(&sent);
    assert_eq!(queries.len(), 1, "{queries:?}");
    let (token, query) = &queries[0];
    assert_eq!(token.model, MODEL_COPY);
    let Query::MessagesByIds { conv, ids: asked } = query else {
        panic!("{query:?}");
    };
    assert_eq!((*conv, asked), (ConversationId(1), &ids));
    // The core answers oldest first.
    let page = TimelinePage {
        conv: ConversationId(1),
        rows: vec![message(1, 1, false), message(1, 3, false)],
        has_older: false,
        has_newer: false,
        now: NOW,
    };
    let ch = src.on_event(&result(*token, QueryData::MessagesByIds(page)));
    assert!(ch.copy);
    let answer = src.take_copy().expect("an answer");
    let text = answer.text.expect("a text");
    let lines: Vec<&str> = text.expose().lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].ends_with("Ari Arden: 1:1"), "{lines:?}");
    assert!(lines[1].ends_with("You: 1:3"), "{lines:?}");
    assert!(
        lines[0].starts_with("[") && lines[0].contains("] "),
        "{lines:?}"
    );
    assert!(src.take_copy().is_none(), "taken once");
}

#[test]
fn a_failed_read_copies_nothing_and_says_so() {
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5)]);
    src.reload();
    src.open_conversation(Some(ConversationId(1)));
    settle(&mut src, &sent, &store);
    src.copy_selected(ConversationId(1), vec![MessageId(100_001)]);
    let (token, _) = take_queries(&sent).remove(0);
    let ch = src.on_event(&UiEvent::QueryResult {
        token,
        result: Err(std::sync::Arc::new(CoreError::Stopped)),
    });
    assert!(ch.copy);
    let answer = src.take_copy().expect("an answer");
    assert!(answer.text.is_none());
    assert!(!answer.told.is_empty());
}

/// M2c: Save as Markdown of the selection reads the messages like Copy as Text, and the file is
/// `write_selection` over the very rows the timeline builds, named by the oldest message.
#[test]
fn save_as_markdown_of_the_selection_asks_the_core_and_writes_the_transcript() {
    use crate::source::SelectionMarkdown;
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5)]);
    src.reload();
    src.open_conversation(Some(ConversationId(1)));
    settle(&mut src, &sent, &store);
    let ids = vec![MessageId(100_003), MessageId(100_001)];
    let ch = src.markdown_selected(ConversationId(1), ids.clone());
    assert!(!ch.markdown_selected, "the answer comes with the core's");
    let (token, query) = take_queries(&sent).remove(0);
    assert_eq!(token.model, MODEL_MARKDOWN);
    assert!(matches!(query, Query::MessagesByIds { .. }), "{query:?}");
    let rows = vec![message(1, 1, false), message(1, 3, false)];
    let page = TimelinePage {
        conv: ConversationId(1),
        rows: rows.clone(),
        has_older: false,
        has_newer: false,
        now: NOW,
    };
    let ch = src.on_event(&result(token, QueryData::MessagesByIds(page)));
    assert!(ch.markdown_selected && !ch.copy);
    let Some(SelectionMarkdown::Ready {
        conv,
        ids: asked_ids,
        name,
        text,
        lost_styles,
    }) = src.take_markdown_selected()
    else {
        panic!("a file");
    };
    assert_eq!((conv, asked_ids), (ConversationId(1), ids));
    assert_eq!(lost_styles, 0);
    assert!(name.expose().ends_with(".md"), "the name");
    assert!(src.take_copy().is_none(), "the clipboard is not touched");
    // The same bytes as the writer over the same rows.
    let time = src.time();
    let built = src.rows_of(&rows, None, false, &ReadMore::default(), &time);
    let texts: HashMap<MessageId, &kourier_model::Text> = rows
        .iter()
        .filter_map(|r| match &r.body {
            Body::Text(t) => Some((r.id, t)),
            _ => None,
        })
        .collect();
    let want =
        crate::markdown::write_selection(&built, &texts, &HashMap::new(), &NameMap::new(), &time);
    assert_eq!(text.expose(), &want.text);
    let file = text.expose();
    assert!(file.starts_with("## "), "{file}");
    assert!(file.contains("**Ari Arden**, "), "{file}");
    assert!(file.contains("**You**, "), "{file}");
    assert!(src.take_markdown_selected().is_none(), "taken once");

    // Rows that give nothing, and a failed read.
    src.markdown_selected(ConversationId(1), vec![MessageId(100_001)]);
    let (token, _) = take_queries(&sent).remove(0);
    let empty = TimelinePage {
        conv: ConversationId(1),
        rows: Vec::new(),
        has_older: false,
        has_newer: false,
        now: NOW,
    };
    src.on_event(&result(token, QueryData::MessagesByIds(empty)));
    assert_eq!(src.take_markdown_selected(), Some(SelectionMarkdown::Empty));
    src.markdown_selected(ConversationId(1), vec![MessageId(100_001)]);
    let (token, _) = take_queries(&sent).remove(0);
    let ch = src.on_event(&UiEvent::QueryResult {
        token,
        result: Err(std::sync::Arc::new(CoreError::Stopped)),
    });
    assert!(ch.markdown_selected);
    assert_eq!(
        src.take_markdown_selected(),
        Some(SelectionMarkdown::Failed)
    );
}

/// Opens chat 1 and answers the Markdown ask for `rows`; the answer, if one comes.
fn markdown_answer_for(rows: Vec<CoreMessage>) -> Option<crate::source::SelectionMarkdown> {
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5)]);
    src.reload();
    src.open_conversation(Some(ConversationId(1)));
    settle(&mut src, &sent, &store);
    let ids: Vec<MessageId> = rows.iter().map(|r| r.id).collect();
    src.markdown_selected(ConversationId(1), ids);
    let (token, _) = take_queries(&sent).remove(0);
    let page = TimelinePage {
        conv: ConversationId(1),
        rows,
        has_older: false,
        has_newer: false,
        now: NOW,
    };
    src.on_event(&result(token, QueryData::MessagesByIds(page)));
    src.take_markdown_selected()
}

/// H1: a view-once message in the selection writes its header and the timeline's word for it; the
/// caption never reaches the file.
#[test]
fn a_view_once_caption_never_reaches_the_markdown_file() {
    use crate::source::SelectionMarkdown;
    let mut once = message(1, 1, false);
    once.view_once = true;
    once.body = Body::Text(kourier_model::Text::plain("door code 4417"));
    let Some(SelectionMarkdown::Ready { text, .. }) =
        markdown_answer_for(vec![once, message(1, 2, false)])
    else {
        panic!("a file");
    };
    let file = text.expose();
    assert!(!file.contains("4417"), "{file}");
    assert!(file.contains("*View-once media*"), "{file}");
    assert!(file.contains("**Ari Arden**, "), "{file}");
    assert!(file.contains("1:2"), "the other message stays: {file}");
}

/// L7: a long text whose rest is not joined yet is written cut, and one line says so.
#[test]
fn a_long_text_not_joined_yet_is_written_cut_with_a_line_that_says_so() {
    use crate::source::SelectionMarkdown;
    let mut long = message(1, 1, false);
    long.body = Body::Media {
        attachments: vec![kourier_model::Attachment {
            long_text: true,
            ..kourier_model::Attachment::default()
        }],
        caption: Some(kourier_model::Text::plain("the cut start")),
    };
    let Some(SelectionMarkdown::Ready { text, .. }) = markdown_answer_for(vec![long]) else {
        panic!("a file");
    };
    let file = text.expose();
    assert!(
        file.contains("the cut start  \n*the rest of this message has not arrived yet*"),
        "{file}"
    );
}

/// L2: Save as Markdown and Copy as Text each keep an answer slot of their own: asking one, then the
/// other before the core answers, answers both.
#[test]
fn markdown_and_copy_as_text_do_not_cancel_each_other() {
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5)]);
    src.reload();
    src.open_conversation(Some(ConversationId(1)));
    settle(&mut src, &sent, &store);
    let ids = vec![MessageId(100_001)];
    src.markdown_selected(ConversationId(1), ids.clone());
    src.copy_selected(ConversationId(1), ids);
    let queries = take_queries(&sent);
    assert_eq!(queries.len(), 2, "{queries:?}");
    let page = || {
        QueryData::MessagesByIds(TimelinePage {
            conv: ConversationId(1),
            rows: vec![message(1, 1, false)],
            has_older: false,
            has_newer: false,
            now: NOW,
        })
    };
    let ch = src.on_event(&result(queries[0].0, page()));
    assert!(ch.markdown_selected && !ch.copy);
    assert!(src.take_markdown_selected().is_some(), "the file");
    let ch = src.on_event(&result(queries[1].0, page()));
    assert!(ch.copy && !ch.markdown_selected);
    assert!(
        src.take_copy().is_some_and(|c| c.text.is_some()),
        "the copy"
    );
}

/// L3: an answer for a chat that is no longer the open one is dropped.
#[test]
fn a_markdown_answer_for_a_chat_that_is_no_longer_open_is_dropped() {
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5), (2, 5)]);
    src.reload();
    src.open_conversation(Some(ConversationId(1)));
    settle(&mut src, &sent, &store);
    src.markdown_selected(ConversationId(1), vec![MessageId(100_001)]);
    let (token, _) = take_queries(&sent).remove(0);
    src.open_conversation(Some(ConversationId(2)));
    let page = TimelinePage {
        conv: ConversationId(1),
        rows: vec![message(1, 1, false)],
        has_older: false,
        has_newer: false,
        now: NOW,
    };
    let ch = src.on_event(&result(token, QueryData::MessagesByIds(page)));
    assert!(!ch.markdown_selected);
    assert!(src.take_markdown_selected().is_none());
}

/// A message on a disappearing timer, `text` its body.
fn disappearing(n: i64, text: &str) -> CoreMessage {
    let mut m = message(1, n, false);
    m.body = Body::Text(kourier_model::Text::plain(text));
    m.expiry = Some(kourier_model::Expiry {
        kind: kourier_model::DisappearKind::AfterRead,
        timer: std::time::Duration::from_secs(3600),
        started_at: Some(NOW),
    });
    m
}

/// Review R-M2 H1, his answer "One-line notice": a disappearing message stays out of the file whole
/// (no header, no text) and one italic line on top counts them; a deleted one keeps its placeholder
/// and a view-once one its note, in Export Selected's order.
#[test]
fn disappearing_messages_are_left_out_and_one_line_counts_them() {
    use crate::source::SelectionMarkdown;
    let mut deleted = disappearing(3, "was deleted 5150");
    deleted.deleted = Some(kourier_model::Deletion::ForEveryone { by: None });
    let mut once = disappearing(4, "view once 6262");
    once.view_once = true;
    let rows = vec![
        disappearing(1, "burn after reading 7731"),
        message(1, 2, false),
        deleted,
        once,
        disappearing(5, "the second secret 8842"),
    ];
    let Some(SelectionMarkdown::Ready { text, .. }) = markdown_answer_for(rows) else {
        panic!("a file");
    };
    let file = text.expose();
    assert!(
        file.starts_with("*2 disappearing messages were left out*\n\n## "),
        "{file}"
    );
    for secret in ["7731", "5150", "6262", "8842"] {
        assert!(!file.contains(secret), "{secret}: {file}");
    }
    assert!(file.contains("1:2"), "the other message stays: {file}");
    assert!(file.contains("*View-once media*"), "{file}");
    // Three headers: the plain message, the deleted one's placeholder, the view-once note.
    let headers = file.lines().filter(|l| l.starts_with("### ")).count();
    assert_eq!(headers, 3, "{file}");

    // One of them: the singular; none: no line.
    let one = markdown_answer_for(vec![disappearing(1, "x 7731"), message(1, 2, false)]);
    let Some(SelectionMarkdown::Ready { text, .. }) = one else {
        panic!("a file");
    };
    assert!(
        text.expose()
            .starts_with("*1 disappearing message was left out*\n\n## "),
        "{}",
        text.expose()
    );
    let none = markdown_answer_for(vec![message(1, 2, false)]);
    let Some(SelectionMarkdown::Ready { text, .. }) = none else {
        panic!("a file");
    };
    assert!(text.expose().starts_with("## "), "{}", text.expose());
}

/// A selection of disappearing messages only has nothing to write: the save says there is nothing
/// in the selection to save, not a file with only the line.
#[test]
fn a_selection_of_disappearing_messages_only_is_empty() {
    assert_eq!(
        markdown_answer_for(vec![disappearing(1, "a 7731"), disappearing(2, "b 8842")]),
        Some(crate::source::SelectionMarkdown::Empty)
    );
}
