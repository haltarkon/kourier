//! The view-once step of core.db (`00NN_view_once.sql`): what an earlier build stored of a
//! view-once file becomes the "view-once" line, and its rows of files go (the bytes go with the
//! sweep at the next start). Everything else stays. The step is found by its name, so its number
//! can change at a landing.

use kourier_db::rusqlite::Connection;
use kourier_model::Body;

const STEP: &str = "_view_once";

fn step_index() -> usize {
    kourier_core::MIGRATIONS
        .steps
        .iter()
        .position(|m| m.name.ends_with(STEP))
        .expect("the step is registered")
}

fn ids(conn: &Connection, sql: &str) -> Vec<i64> {
    let mut stmt = conn.prepare(sql).expect("prepare");
    stmt.query_map([], |r| r.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

type Stored = (String, String, Option<String>, bool);

fn message(conn: &Connection, id: i64) -> Stored {
    conn.query_row(
        "SELECT body_kind, body, preview, raw IS NOT NULL FROM messages WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .expect("row")
}

#[test]
fn the_view_once_step_leaves_only_the_line_of_a_stored_view_once_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let key = kourier_db::DbKey::from([7; 32]);
    let mut conn = kourier_db::open(&dir.path().join("core.db"), &key).expect("open");
    let before =
        kourier_db::Migrations::new("core", &kourier_core::MIGRATIONS.steps[..step_index()]);
    kourier_db::migrate(&mut conn, &before).expect("the schema before the step");
    // 1: an ordinary picture; 2: a view-once picture, downloaded; 3: a view-once video with a
    // download under way; 4: a view-once sticker; 5: a view-once text (no file: stays); 6: a
    // line that was stored as a line already.
    let msg = |id: i64, view_once: bool, kind: &str| {
        format!(
            "INSERT INTO messages(id, account_id, conversation_id, net_scope, net_author, net_local,
                 origin, sort_key, sent_at, received_at, view_once, body_kind, body, preview, raw)
               VALUES ({id}, 1, 1, 0, 'aci:b', '{id}', 'Remote', {id}0, {id}0, {id}0, {}, '{kind}',
                 '{{\"old\":{id}}}', 'words {id}', x'01');",
            i64::from(view_once)
        )
    };
    conn.execute_batch(&format!(
        "INSERT INTO accounts(id, uuid, network, state, created_at)
           VALUES (1, '6b3f0c1e-1d2a-4c5b-9e8f-0a1b2c3d4e5f', 'fake', 'Active', 0);
         INSERT INTO conversations(id, account_id, conv_key, kind) VALUES (1, 1, 'aci:b', 'Direct');
         INSERT INTO files(id, account_id, path, key, size, purpose) VALUES
           (1, 1, 'a', x'00', 1, 'attachment'), (2, 1, 'b', x'00', 1, 'thumb'),
           (3, 1, 'c', x'00', 1, 'attachment'), (4, 1, 'd', x'00', 1, 'thumb'),
           (5, 1, 'e', x'00', 1, 'attachment');
         {}{}{}{}{}{}
         INSERT INTO attachments(id, message_id, idx, kind, state, remote, file_id,
                                 thumb_file_id, preview) VALUES
           (1, 1, 0, 'Image', '\"Local\"', x'01', 1, 2, NULL),
           (2, 2, 0, 'Image', '\"Local\"', x'01', 3, 4, NULL),
           (3, 3, 0, 'Video', '\"Downloading\"', x'01', NULL, NULL, x'ff'),
           (4, 4, 0, 'Image', '\"Local\"', x'01', 5, NULL, NULL);
         INSERT INTO attachment_downloads(attachment_id, account_id, path, key, requested_at)
           VALUES (3, 1, 'f', x'00', 0);",
        msg(1, false, "Media"),
        msg(2, true, "Media"),
        msg(3, true, "Media"),
        msg(4, true, "Sticker"),
        msg(5, true, "Text"),
        msg(6, true, "Unsupported"),
    ))
    .expect("old rows");

    kourier_db::migrate(&mut conn, &kourier_core::MIGRATIONS).expect("migrate");

    for id in [2, 3, 4] {
        let (kind, body, preview, raw) = message(&conn, id);
        assert_eq!(kind, "Unsupported", "message {id}");
        assert_eq!(
            serde_json::from_str::<Body>(&body).expect("a body"),
            Body::Unsupported {
                kind_hint: "view-once".into(),
                summary: None
            },
            "message {id}"
        );
        assert_eq!((preview, raw), (None, false), "message {id}");
    }
    for (id, kind) in [(1, "Media"), (5, "Text"), (6, "Unsupported")] {
        assert_eq!(
            message(&conn, id),
            (
                kind.to_owned(),
                format!("{{\"old\":{id}}}"),
                Some(format!("words {id}")),
                true
            ),
            "message {id} is left alone"
        );
    }
    assert_eq!(ids(&conn, "SELECT id FROM attachments"), [1]);
    assert_eq!(ids(&conn, "SELECT id FROM files ORDER BY id"), [1, 2]);
    assert_eq!(ids(&conn, "SELECT count(*) FROM attachment_downloads"), [0]);
    // The chat's gallery no longer lists them.
    assert_eq!(
        ids(&conn, "SELECT id FROM messages WHERE media_visual = 1"),
        [1]
    );
}
