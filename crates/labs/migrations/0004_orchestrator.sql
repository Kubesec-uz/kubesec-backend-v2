-- lab-orchestrator's bookkeeping (step 13, W1, D-131): when an ended session's environment was
-- removed, and which "few minutes left" notice (10, 5, 1) was sent last, so a restart neither
-- repeats a notice nor forgets an environment.

ALTER TABLE labs.sessions
    ADD COLUMN destroyed_at  timestamptz,
    ADD COLUMN expiring_sent int CHECK (expiring_sent IN (10, 5, 1));

-- Ended sessions whose environment still has to be removed.
CREATE INDEX sessions_to_destroy_idx ON labs.sessions (ended_at)
    WHERE environment IS NOT NULL AND destroyed_at IS NULL
      AND state IN ('expired', 'stopped', 'error');
