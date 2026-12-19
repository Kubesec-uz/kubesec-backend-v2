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

-- The stream of a lesson at a provider that takes one (YouTube): bound to the broadcast.
CREATE TABLE live.stream_keys (
    lecture_id         uuid PRIMARY KEY REFERENCES live.lectures (id) ON DELETE CASCADE,
    provider           text NOT NULL CHECK (provider IN ('youtube')),
    provider_stream_id text NOT NULL,
    server_url         text NOT NULL,
    backup_server_url  text,
    stream_key_sealed  text NOT NULL,
    created_at         timestamptz NOT NULL DEFAULT now(),
    rotated_at         timestamptz
);
