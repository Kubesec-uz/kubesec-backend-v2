-- Step 12 PART B item 6: what the provider adapters keep. Secrets are stored only sealed
-- (platform::sealer::SecretSealer); the sealing context names the row, e.g.
-- `live.provider_accounts:youtube` or `live.stream_keys:<lecture id>`.
-- Owner: providers (W3).

-- The platform's own provider account; one row per provider (only YouTube has one).
CREATE TABLE live.provider_accounts (
    provider             text PRIMARY KEY CHECK (provider IN ('youtube')),
    channel_id           text NOT NULL,
    channel_title        text NOT NULL,
    refresh_token_sealed text NOT NULL,
    connected_by         uuid NOT NULL,
    connected_at         timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now()
);

-- The stream of a lesson at a provider that takes one (YouTube): bound to the broadcast
-- `provider_session_id`. No foreign key to live.lectures: the provider may be asked to create the
-- session while the lesson's row is still uncommitted, and the check would wait for that
-- transaction, which waits for the provider (docs/decisions.md D-104).
CREATE TABLE live.stream_keys (
    lecture_id          uuid PRIMARY KEY,
    provider            text NOT NULL CHECK (provider IN ('youtube')),
    provider_session_id text NOT NULL UNIQUE,
    provider_stream_id  text NOT NULL,
    server_url          text NOT NULL,
    backup_server_url   text,
    stream_key_sealed   text NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    rotated_at          timestamptz
);

-- What BigBlueButton's `create` needs again at every start and join: its meetings live only in
-- the server's memory and end a few minutes after the last participant leaves. The meeting id is
-- the lesson id.
CREATE TABLE live.bbb_meetings (
    meeting_id text PRIMARY KEY,
    name       text NOT NULL,
    record     boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
