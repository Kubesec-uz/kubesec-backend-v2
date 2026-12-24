-- Where a learner stopped reading a text lesson (step 21): the id of the last heading they
-- reached. A table of its own: a reading position says nothing about progress. (0003 is the
-- visual lesson kind of the same step.)
CREATE TABLE learning.lesson_anchors (
    user_id    uuid NOT NULL,
    lesson_id  uuid NOT NULL,
    anchor     text NOT NULL CHECK (anchor ~ '^[a-z0-9][a-z0-9-]{0,79}$'),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, lesson_id)
);
