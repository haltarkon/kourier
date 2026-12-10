-- Video previews.
--
-- `preview`: the small picture a message carries with a video (a JPEG, kept only when it is
-- small), drawn until the file has a frame of its own. NULL for everything else. No row is
-- converted.
ALTER TABLE attachments ADD COLUMN preview BLOB;

-- Videos downloaded before this step were looked at by the derive step and set aside
-- (`Outcome::Nothing` sets `derived_at`), so they would never get a frame. Hand them back to it:
-- `pending_derives` finds every row with `derived_at IS NULL` at the next start. The rule is
-- `DeriveJob::is_video` (a video, or a GIF of a `video/` type; no long text, no sticker);
-- change the two together.
UPDATE attachments SET derived_at = NULL
 WHERE file_id IS NOT NULL AND thumb_file_id IS NULL AND long_text = 0
   AND derived_at IS NOT NULL
   AND (kind = 'Video' OR (kind = 'Gif' AND lower(coalesce(mime, '')) LIKE 'video/%'))
   AND message_id NOT IN (SELECT id FROM messages WHERE body_kind = 'Sticker');
