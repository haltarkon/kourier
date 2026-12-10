//! View-once media is not kept here: the core stores the "view-once" line and no file, whatever
//! a backend sends. On the fake that PLAYS WhatsApp, which here sends what a backend must not:
//! the attachment with its pointer.

use std::time::Duration;

use crate::support;

use kourier_backend_api::{BackendEvent, IncomingMessage};
use kourier_core::facade::{MessageRow, UiCommand};
use kourier_fake::Script;
use kourier_fake::attachments::{synthetic_clip, synthetic_image};
use kourier_fake::scripts::{T0, remote};
use kourier_model::{
    Attachment, AttachmentKind, BackendBlob, Body, ConversationId, MsgTarget, NetworkKind,
    Placeholder, QuoteSnapshot, ReplyTo, TargetAuthor, Text,
};
use support::send::{ME, alice, d_alice, setup, uid};
use support::{Env, WAIT, add_linked_as};

const WORDS: &str = "only once words";

fn line() -> Body {
    Body::Unsupported {
        kind_hint: "view-once".into(),
        summary: None,
    }
}

fn file(local: i64, attachment: Attachment, view_once: bool) -> IncomingMessage {
    let mut m = remote(&d_alice(), &alice(), &local.to_string(), local, "");
    m.body = Body::Media {
        attachments: vec![attachment],
        caption: view_once.then(|| Text::plain(WORDS)),
    };
    m.view_once = view_once;
    m.raw = view_once.then(|| BackendBlob::new(1, vec![7; 16]));
    m
}

/// A video that carries the small picture its sender made of it.
fn clip() -> Attachment {
    let mut frame = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 48, image::Rgb([10, 20, 30]))
        .write_to(&mut frame, image::ImageFormat::Jpeg)
        .expect("encoded");
    Attachment {
        preview: Some(frame.into_inner()),
        ..synthetic_clip("LEHV6nWB2yk8pyo0adR*.7kCMdnj")
    }
}

fn conv_of(env: &Env) -> ConversationId {
    env.peek(|c| {
        c.query_row(
            "SELECT id FROM conversations WHERE conv_key = ?1",
            [d_alice().encode()],
            |r| r.get(0).map(ConversationId),
        )
        .expect("conversation")
    })
}

async fn run(script: Script) -> Env {
    let mut env = Env::playing(NetworkKind::WhatsApp, script).await;
    env.handle
        .send(UiCommand::SetVideoDownload { on: true })
        .expect("send");
    env.handle.send(UiCommand::UiReady).expect("send");
    let account = add_linked_as(&mut env, NetworkKind::WhatsApp).await;
    env.wait_finished(account).await;
    env
}

fn count(env: &Env, sql: &str) -> i64 {
    env.peek(|c| c.query_row(sql, [], |r| r.get(0)).expect("count"))
}

/// Waits until the ordinary picture (the control) is here with its thumbnail: by then the core
/// has planned the downloads of everything the script delivered before it ended.
async fn ordinary_picture_is_here(env: &Env) {
    let deadline = tokio::time::Instant::now() + WAIT * 3;
    while count(
        env,
        "SELECT count(*) FROM attachments WHERE thumb_file_id IS NOT NULL",
    ) == 0
    {
        assert!(tokio::time::Instant::now() < deadline, "no thumbnail");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn assert_line(row: &MessageRow) {
    assert_eq!(row.body, line());
    assert!(row.view_once);
    assert!(row.actions.save_attachments.is_empty());
    assert!(!row.actions.forward && !row.actions.save_markdown);
}

/// A view-once photo, a view-once video, one that fills the placeholder of an undecryptable
/// message and one of an imported history: each is the line. No attachment, pointer, file,
/// download, sender's picture, caption or raw bytes of any of them is kept, with "Download videos
/// automatically" on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_view_once_file_is_only_the_line() {
    let mut lost = remote(&d_alice(), &alice(), &(T0 + 4).to_string(), T0 + 4, "");
    lost.body = Body::Placeholder(Placeholder::Undecryptable { resendable: true });
    let script = Script::new("once", vec![uid(ME)])
        .deliver(setup())
        .deliver(vec![BackendEvent::HistoryBatch {
            conv: d_alice(),
            messages: vec![file(T0 - 10, synthetic_image(900, 600, 14), true)],
            has_more: false,
            progress: None,
        }])
        .deliver(vec![
            BackendEvent::Message(file(T0 + 2, synthetic_image(900, 600, 12), true)),
            BackendEvent::Message(file(T0 + 3, clip(), true)),
            BackendEvent::Message(lost),
        ])
        .deliver(vec![
            BackendEvent::Message(file(T0 + 4, synthetic_image(900, 600, 13), true)),
            BackendEvent::Message(file(T0 + 5, synthetic_image(900, 600, 11), false)),
        ]);
    let env = run(script).await;
    ordinary_picture_is_here(&env).await;

    assert_eq!(count(&env, "SELECT count(*) FROM attachments"), 1);
    assert_eq!(
        count(&env, "SELECT count(*) FROM files WHERE purpose <> 'avatar'"),
        2,
        "the ordinary picture and its thumbnail"
    );
    assert_eq!(count(&env, "SELECT count(*) FROM attachment_downloads"), 0);
    assert_eq!(
        count(
            &env,
            "SELECT count(*) FROM messages WHERE view_once = 1
               AND (raw IS NOT NULL OR preview IS NOT NULL)"
        ),
        0
    );
    assert_eq!(
        count(
            &env,
            &format!("SELECT count(*) FROM messages WHERE instr(body, '{WORDS}') > 0")
        ),
        0
    );
    let rows = env.timeline(conv_of(&env)).await;
    let once: Vec<&MessageRow> = rows.iter().filter(|r| r.view_once).collect();
    assert_eq!(once.len(), 4, "history, photo, video, filled placeholder");
    once.into_iter().for_each(assert_line);
    let ordinary = rows.last().expect("the ordinary picture");
    assert!(matches!(
        &ordinary.body,
        Body::Media { attachments, .. } if attachments[0].kind == AttachmentKind::Image
    ));
}

/// A reply that quotes a view-once message shows none of its words, whatever the sender's copy
/// of it says.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quote_of_a_view_once_message_shows_none_of_its_words() {
    let mut reply = remote(&d_alice(), &alice(), &(T0 + 2).to_string(), T0 + 2, "look");
    reply.reply_to = Some(ReplyTo {
        target: MsgTarget {
            conv: Some(d_alice()),
            author: TargetAuthor::User(alice()),
            local: (T0 + 1).to_string().into(),
            alternates: Vec::new(),
        },
        author: Some(alice()),
        snapshot: Some(QuoteSnapshot {
            text: Some(Text::plain(WORDS)),
            attachment: Some(AttachmentKind::Image),
            ..QuoteSnapshot::default()
        }),
    });
    let script = Script::new("quoted-once", vec![uid(ME)])
        .deliver(setup())
        .deliver(vec![
            BackendEvent::Message(file(T0 + 1, synthetic_image(90, 60, 12), true)),
            BackendEvent::Message(reply),
        ]);
    let env = run(script).await;
    let rows = env.timeline(conv_of(&env)).await;
    let quote = rows
        .last()
        .and_then(|r| r.reply.as_ref())
        .expect("the quote");
    let once = rows.iter().find(|r| r.view_once).expect("the line");
    assert_eq!(quote.target, Some(once.id));
    assert!(quote.view_once, "the quote says what it was");
    assert_eq!(quote.text, None);
    assert_eq!(
        quote.attachment,
        Some(AttachmentKind::Image),
        "still a photo"
    );
    assert_eq!(quote.snapshot.as_ref().and_then(|s| s.text.as_ref()), None);
    assert_eq!(quote.thumb, None);
}
