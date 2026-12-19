-- The roles an administrator can give (`accounts::identity::Role`; `student` is every account's), as
-- Keycloak had them at `roles_at`: the `iat` of the newest token the person called the API with, or
-- the time of a change through the admin API. Read by GET /admin/teachers (docs/decisions.md D-114).
ALTER TABLE accounts.profiles
    ADD COLUMN roles text[] NOT NULL DEFAULT '{}',
    ADD COLUMN roles_at timestamptz;
CREATE INDEX profiles_roles_idx ON accounts.profiles USING gin (roles);
