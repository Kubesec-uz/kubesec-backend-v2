-- billing: plans and prices, orders, provider transactions (Payme, Click) and subscriptions.
-- Money is integer tiyin. The subscription row is derived from paid orders (see domain::replay).

CREATE TABLE billing.plans (
    code     text PRIMARY KEY CHECK (code IN ('free', 'pro', 'team')),
    name     text NOT NULL,
    features text[] NOT NULL DEFAULT '{}',
    position int NOT NULL
);
-- Names from the design; features are placeholders until product copy exists (prices: admin/seed).
INSERT INTO billing.plans (code, name, features, position) VALUES
    ('free', 'Bepul', ARRAY['Kirish kurslari', 'Barcha darsliklar va maqolalar', '[N] ta amaliy lab', 'Hamjamiyat va forum'], 1),
    ('pro', 'Pro', ARRAY['Barcha kurslar', 'Cheksiz labʼlar', 'Imtihonlar va sertifikatlar', 'CTF musobaqalarda ishtirok', 'CKS tayyorgarlik toʻplami'], 2),
    ('team', 'Jamoa', ARRAY['[IMKONIYAT]'], 3);

CREATE TABLE billing.plan_prices (
    plan         text NOT NULL REFERENCES billing.plans (code),
    period       text NOT NULL CHECK (period IN ('monthly', 'yearly')),
    amount_tiyin bigint NOT NULL CHECK (amount_tiyin > 0),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (plan, period),
    CHECK (plan <> 'free')
);

CREATE TABLE billing.orders (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    plan            text NOT NULL REFERENCES billing.plans (code) CHECK (plan <> 'free'),
    period          text NOT NULL CHECK (period IN ('monthly', 'yearly')),
    provider        text NOT NULL CHECK (provider IN ('payme', 'click')),
    amount_tiyin    bigint NOT NULL CHECK (amount_tiyin > 0),
    status          text NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'paid', 'cancelled', 'refunded')),
    idempotency_key text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    paid_at         timestamptz,
    cancelled_at    timestamptz,
    refunded_at     timestamptz,
    UNIQUE (user_id, idempotency_key),
    CHECK ((status = 'pending') = (paid_at IS NULL AND cancelled_at IS NULL)),
    CHECK ((status = 'refunded') = (refunded_at IS NOT NULL))
);
CREATE INDEX orders_user_idx ON billing.orders (user_id, created_at DESC);
CREATE INDEX orders_status_idx ON billing.orders (status, created_at DESC);

-- One row per provider transaction (Payme `id`, Click `click_trans_id`).
-- state: created → performed | cancelled; performed → refunded (Payme cancel after perform).
CREATE SEQUENCE billing.click_prepare_id_seq;
CREATE TABLE billing.payment_transactions (
    id                uuid PRIMARY KEY,
    provider          text NOT NULL CHECK (provider IN ('payme', 'click')),
    provider_txn_id   text NOT NULL,
    order_id          uuid NOT NULL REFERENCES billing.orders (id),
    amount_tiyin      bigint NOT NULL CHECK (amount_tiyin > 0),
    state             text NOT NULL DEFAULT 'created'
                      CHECK (state IN ('created', 'performed', 'cancelled', 'refunded')),
    provider_time_ms  bigint,          -- Payme `time` (creation in Payme, ms); GetStatement filters on it
    create_time       timestamptz NOT NULL,
    perform_time      timestamptz,
    cancel_time       timestamptz,
    cancel_reason     int,
    click_prepare_id  bigint UNIQUE,   -- merchant_prepare_id / merchant_confirm_id sent to Click
    click_paydoc_id   bigint,
    UNIQUE (provider, provider_txn_id),
    CHECK ((state IN ('performed', 'refunded')) = (perform_time IS NOT NULL)),
    CHECK ((state IN ('cancelled', 'refunded')) = (cancel_time IS NOT NULL)),
    CHECK ((provider = 'click') = (click_prepare_id IS NOT NULL))
);
CREATE INDEX payment_transactions_order_idx ON billing.payment_transactions (order_id);
CREATE INDEX payment_transactions_statement_idx
    ON billing.payment_transactions (provider, provider_time_ms);
-- At most one live (created or performed) transaction per order.
CREATE UNIQUE INDEX payment_transactions_one_live_idx
    ON billing.payment_transactions (order_id) WHERE state IN ('created', 'performed');

-- Derived from paid orders; rewritten whenever an order is paid or refunded.
CREATE TABLE billing.subscriptions (
    user_id            uuid PRIMARY KEY,
    plan               text NOT NULL REFERENCES billing.plans (code),
    period             text NOT NULL CHECK (period IN ('monthly', 'yearly')),
    current_period_end timestamptz NOT NULL,
    last_order_id      uuid NOT NULL REFERENCES billing.orders (id),
    updated_at         timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE billing.outbox (
    id           uuid PRIMARY KEY,
    aggregate    text NOT NULL,
    type         text NOT NULL,
    version      int NOT NULL,
    payload      jsonb NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    available_at timestamptz NOT NULL DEFAULT now(),
    published_at timestamptz,
    failed_at    timestamptz,
    attempts     int NOT NULL DEFAULT 0,
    last_error   text
);
CREATE INDEX outbox_pending_idx ON billing.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;
