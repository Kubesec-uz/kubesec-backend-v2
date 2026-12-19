-- Step 12: class and live lesson notifications, and a link to what a notification is about.
ALTER TABLE notifications.notifications DROP CONSTRAINT notifications_kind_check;
ALTER TABLE notifications.notifications ADD CONSTRAINT notifications_kind_check CHECK (kind IN (
    'welcome', 'certificate_issued', 'exam_passed',
    'payment_succeeded', 'payment_refunded', 'forum_reply',
    'class_assignment', 'class_deadline', 'class_announcement', 'live_starting'));
ALTER TABLE notifications.notifications
    ADD COLUMN link text CHECK (link ~ '^/[A-Za-z0-9/_?=&%.-]*$' AND char_length(link) <= 300);
