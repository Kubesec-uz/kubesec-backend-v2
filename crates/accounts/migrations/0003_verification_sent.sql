-- When the "confirm your e-mail" message was last sent to the person: one message per minute.
ALTER TABLE accounts.profiles ADD COLUMN verification_sent_at timestamptz;
