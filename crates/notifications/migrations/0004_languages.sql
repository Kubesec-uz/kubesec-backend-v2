-- Step 19 (D-203): notifications are rendered in the reader's language. `title_text` and
-- `body_text` hold the title and the text as a text key with its arguments
-- (`platform::text::StoredMsg`); `title` and `body` keep the Uzbek rendering for rows written
-- before step 19 and for a text renamed since.
ALTER TABLE notifications.notifications
    ADD COLUMN title_text jsonb,
    ADD COLUMN body_text  jsonb;

-- E-mails are written in the recipient's profile language when they are queued; the sender
-- labels them with it (`Content-Language`).
ALTER TABLE notifications.emails
    ADD COLUMN locale text NOT NULL DEFAULT 'uz' CHECK (locale IN ('uz', 'ru', 'en'));
