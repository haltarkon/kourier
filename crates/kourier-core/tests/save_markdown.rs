//! M2b, "Save as Markdown…" below the UI: the flag `MessageActions::save_markdown` (the rule
//! `actions::save_markdown`) on a core. A view-once file keeps no caption (architecture §3.5); a
//! view-once TEXT of WhatsApp is stored as it is, and the view-once clause is what refuses it.
//! The flag says what the MESSAGE allows; the chat's verdict is Export
//! Selected's (`ConversationDetail::export`), which the UI combines with it.

use crate::support;

use kourier_backend_api::BackendEvent;
use kourier_core::facade::{MessageRow, TimelineAnchor, TimelineQuery, UiCommand};
use kourier_core::testing::IngestHarness;
use kourier_fake::Script;
use kourier_fake::attachments::{synthetic_image, synthetic_long_text};
use kourier_fake::scripts::{T0, remote};
use kourier_model::{
    Attachment, Body, ConversationId, ConversationPatch, MsgIdScope, NetworkKind, Text,
};
use support::send::{ME, alice, d_alice, setup, uid};
use support::{Env, WAIT, add_linked_as, eventually};

fn captioned(local: i64, caption: &str, view_once: bool) -> BackendEvent {
    let mut m = remote(&d_alice(), &alice(), &local.to_string(), local, "");
    m.body = Body::Media {
        attachments: vec![synthetic_image(320, 240, 3)],
        caption: Some(Text::plain(caption)),
    };
    m.view_once = view_once;
    BackendEvent::Message(m)
}

fn plain_text(local: i64, body: &str) -> BackendEvent {
    BackendEvent::Message(remote(
        &d_alice(),
        &alice(),
        &local.to_string(),
        local,
        body,
    ))
}

fn long_media(local: i64, whole: &str) -> BackendEvent {
    let mut m = remote(&d_alice(), &alice(), &local.to_string(), local, "");
    m.body = Body::Media {
        attachments: vec![synthetic_long_text(whole)],
        caption: Some(Text::plain(&whole[..2048])),
    };
    BackendEvent::Message(m)
}

fn caption_is(row: &MessageRow, caption: &str) -> bool {
    matches!(&row.body, Body::Media { caption: Some(c), .. } if c.body == caption)
}

/// A view-once text is stored as it is, so only the clause keeps it from the flag; a caption and
/// a text without the mark get the entry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_view_once_text_on_the_fake_playing_whatsapp_gets_no_entry() {
    let mut once = remote(&d_alice(), &alice(), "1", 1, "once words");
    once.view_once = true;
    let mut first = setup();
    first.push(BackendEvent::Message(once));
    first.push(captioned(2, "kept caption", false));
    first.push(plain_text(3, "plain words"));
    let script = Script::new("save-markdown", vec![uid(ME)]).deliver(first);
    let mut env = Env::playing(NetworkKind::WhatsApp, script).await;
    env.handle.send(UiCommand::UiReady).expect("send");
    let account = add_linked_as(&mut env, NetworkKind::WhatsApp).await;
    env.wait_finished(account).await;
    let found = std::cell::RefCell::new(Vec::new());
    eventually("the three rows", WAIT, || async {
        let conv: Option<ConversationId> = env.peek(|c| {
            c.query_row(
                "SELECT id FROM conversations WHERE conv_key = ?1",
                [d_alice().encode()],
                |r| r.get(0).map(ConversationId),
            )
            .ok()
        });
        let Some(conv) = conv else { return false };
        let rows = env.timeline(conv).await;
        let ok = rows.iter().any(|r| r.view_once)
            && rows.iter().any(|r| caption_is(r, "kept caption"))
            && rows
                .iter()
                .any(|r| matches!(&r.body, Body::Text(t) if t.body == "plain words"));
        *found.borrow_mut() = rows;
        ok
    })
    .await;
    let rows = found.into_inner();
    let once = rows
        .iter()
        .find(|r| r.view_once)
        .expect("the view-once row");
    assert!(matches!(&once.body, Body::Text(t) if t.body == "once words"));
    assert!(!once.actions.save_markdown, "view-once: no entry");
    let kept = rows
        .iter()
        .find(|r| caption_is(r, "kept caption"))
        .expect("the captioned row");
    assert!(kept.actions.save_markdown && kept.actions.copy);
    let text = rows
        .iter()
        .find(|r| matches!(&r.body, Body::Text(t) if t.body == "plain words"))
        .expect("the text row");
    assert!(text.actions.save_markdown);
    // Whatever has the entry has Copy Text (the row's `any` needs no term of its own).
    assert!(
        rows.iter()
            .all(|r| !r.actions.save_markdown || r.actions.copy)
    );
}

fn harness(dir: &tempfile::TempDir) -> IngestHarness {
    let mut h = IngestHarness::open(
        &dir.path().join("core.db"),
        &kourier_db::DbKey::from([5; 32]),
        NetworkKind::Fake,
        MsgIdScope::AccountAuthor,
        &[uid(ME)],
    )
    .expect("harness");
    h.set_now(T0 + 600_000);
    h.apply(vec![BackendEvent::ConversationUpsert(
        ConversationPatch::new(d_alice()),
    )])
    .expect("chat");
    h
}

fn rows(h: &IngestHarness) -> Vec<MessageRow> {
    let id: i64 = h
        .connection()
        .query_row(
            "SELECT id FROM conversations WHERE conv_key = ?1",
            [d_alice().encode()],
            |r| r.get(0),
        )
        .expect("conversation");
    h.timeline(&TimelineQuery {
        conv: ConversationId(id),
        anchor: TimelineAnchor::Newest,
        limit: 50,
    })
    .expect("timeline")
    .rows
}

/// A text whose rest is still a file (no download runs on the harness) has no entry: the file
/// would be cut without a word. The same text, joined by the runtime, has it.
#[test]
fn a_long_text_waits_for_its_rest_and_gets_the_entry_when_it_is_joined() {
    let whole = "all of it, word for word. ".repeat(300);
    let dir = tempfile::tempdir().expect("tempdir");
    let mut h = harness(&dir);
    h.apply(vec![long_media(1, &whole)]).expect("apply");
    let all = rows(&h);
    let cut = all
        .iter()
        .find(|r| matches!(&r.body, Body::Media { attachments, .. } if attachments.iter().any(|a: &Attachment| a.long_text)))
        .expect("the cut row");
    assert!(cut.actions.copy, "the cut text can be copied");
    assert!(!cut.actions.save_markdown, "but not saved while it is cut");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_text_gets_the_entry_when_its_rest_is_joined() {
    let whole = "all of it, word for word. ".repeat(300);
    let mut first = setup();
    first.push(long_media(1, &whole));
    let script = Script::new("save-markdown-long", vec![uid(ME)]).deliver(first);
    let mut env = Env::new(kourier_fake::Flavor::SignalLike, script).await;
    env.handle.send(UiCommand::UiReady).expect("send");
    let account = support::add_linked(&mut env).await;
    env.wait_finished(account).await;
    let found = std::cell::RefCell::new(None);
    eventually("the joined text", WAIT, || async {
        let conv: Option<ConversationId> = env.peek(|c| {
            c.query_row(
                "SELECT id FROM conversations WHERE conv_key = ?1",
                [d_alice().encode()],
                |r| r.get(0).map(ConversationId),
            )
            .ok()
        });
        let Some(conv) = conv else { return false };
        let row = env
            .timeline(conv)
            .await
            .into_iter()
            .find(|r| matches!(&r.body, Body::Text(t) if t.body.len() > 2048));
        let ok = row.is_some();
        *found.borrow_mut() = row;
        ok
    })
    .await;
    let row = found.into_inner().expect("the row");
    assert!(
        row.actions.copy && row.actions.save_markdown,
        "joined: the entry"
    );
}
