-- View-once media is not kept on this computer. A message stored with a view-once file becomes
-- the "view-once" line, as a new one does (`ingest::message::hide_view_once`).
--
-- The files go for good: their rows here (a download under way with them, by the cascade), the
-- bytes in the account's blob directory at the next start (the sweep removes what no row names,
-- architecture §5.8).
CREATE TEMP TABLE view_once_files AS
  SELECT a.file_id AS id FROM attachments a JOIN messages m ON m.id = a.message_id
   WHERE m.view_once = 1 AND a.file_id IS NOT NULL
  UNION
  SELECT a.thumb_file_id FROM attachments a JOIN messages m ON m.id = a.message_id
   WHERE m.view_once = 1 AND a.thumb_file_id IS NOT NULL;
DELETE FROM attachments WHERE message_id IN (SELECT id FROM messages WHERE view_once = 1);
DELETE FROM files WHERE id IN (SELECT id FROM view_once_files);
DROP TABLE view_once_files;

UPDATE messages
   SET body_kind = 'Unsupported',
       body = '{"Unsupported":{"kind_hint":"view-once","summary":null}}',
       preview = NULL,
       raw = NULL
 WHERE view_once = 1 AND body_kind IN ('Media', 'Sticker');
