-- CTF instance challenges (step 20, D-231): the ctf module starts a learner's session through
-- `labs::app::LabInstances` with purpose 'ctf'. Such a session is queued, provisioned, limited
-- and ended like any learner session; it earns nothing here (the ctf module scores the flag).

ALTER TABLE labs.sessions DROP CONSTRAINT sessions_purpose_check;
ALTER TABLE labs.sessions ADD CONSTRAINT sessions_purpose_check
    CHECK (purpose IN ('lesson', 'playground', 'test_run', 'catalogue', 'ctf'));
