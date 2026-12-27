-- Step 22: the closed beta. While `KUBESEC_BETA_INVITE_ONLY` is on, a new account needs an invite
-- code (or an administrator). docs/decisions.md D-289 to D-293.

-- When this server first ran with the beta on; no row while it is off. Accounts made in Keycloak
-- before that moment came through the open registration and keep working.
CREATE TABLE accounts.invite_only (
    only_row boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    since    timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE accounts.invite_codes (
    id         uuid PRIMARY KEY,
    -- SHA-256 of the code. The code has 79 random bits and is shown once, to its maker.
    code_hash  bytea NOT NULL UNIQUE CHECK (octet_length(code_hash) = 32),
    note       text NOT NULL CHECK (char_length(note) BETWEEN 1 AND 200),
    max_uses   int NOT NULL CHECK (max_uses BETWEEN 1 AND 1000),
    -- Uses taken: the `pending` and `done` rows of invite_uses, counted in the same transaction.
    used       int NOT NULL DEFAULT 0 CHECK (used BETWEEN 0 AND max_uses),
    expires_at timestamptz NOT NULL,
    created_by uuid NOT NULL,                  -- the administrator
    created_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz
);

-- One sign-up with a code. `pending`: the account is being created; `done`: it exists; `returned`:
-- it could not be created and the code has its use back.
CREATE TABLE accounts.invite_uses (
    id         uuid PRIMARY KEY,               -- also the id of the sign-up's audit entry
    code_id    uuid NOT NULL REFERENCES accounts.invite_codes (id),
    state      text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'done', 'returned')),
    user_id    uuid UNIQUE,                    -- the account (Keycloak user id)
    started_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((state = 'done') = (user_id IS NOT NULL))
);
CREATE INDEX invite_uses_code_idx ON accounts.invite_uses (code_id, started_at);
