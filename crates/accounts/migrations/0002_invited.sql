-- Accounts an admin created: the profile exists before the person signed in for the first time.
-- The first API call clears it (and emits user.registered, as for any new account).
ALTER TABLE accounts.profiles ADD COLUMN invited_at timestamptz;
