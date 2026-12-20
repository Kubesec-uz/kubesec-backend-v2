-- Comments on lessons (`lesson`, key = lesson id), which teachers of the classes the lesson or its
-- course is assigned to may hide (D-117). Authors see their own hidden comments, so the list's
-- index covers hidden rows too.
ALTER TABLE community.comments DROP CONSTRAINT comments_target_kind_check;
ALTER TABLE community.comments ADD CONSTRAINT comments_target_kind_check
    CHECK (target_kind IN ('article', 'doc', 'thread', 'lesson'));

DROP INDEX community.comments_target_idx;
CREATE INDEX comments_target_idx ON community.comments (target_kind, target_key, id);
