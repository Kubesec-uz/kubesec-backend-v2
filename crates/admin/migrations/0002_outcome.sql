-- Actions outside the database (Keycloak, a payment provider) cannot share a transaction with
-- their audit entry. Their entry is committed as `pending` before the call and gets its outcome
-- afterwards, so a crash leaves a visible `pending` entry, never a missing one
-- (docs/decisions.md D-50).
ALTER TABLE admin.audit_log
    ADD COLUMN outcome text NOT NULL DEFAULT 'done' CHECK (outcome IN ('pending', 'done', 'failed')),
    ADD COLUMN finished_at timestamptz;
