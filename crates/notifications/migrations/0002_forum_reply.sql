-- Forum replies (community `thread.replied`).
ALTER TABLE notifications.notifications DROP CONSTRAINT notifications_kind_check;
ALTER TABLE notifications.notifications ADD CONSTRAINT notifications_kind_check CHECK (kind IN (
    'welcome', 'certificate_issued', 'exam_passed',
    'payment_succeeded', 'payment_refunded', 'forum_reply'));
