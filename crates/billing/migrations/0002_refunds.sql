-- Refunds started by an administrator (docs/decisions.md D-53). The row is written before the
-- provider is called and its id is the idempotency key of that call, so repeating an interrupted
-- refund never pays twice.
CREATE TABLE billing.refunds (
    id           uuid PRIMARY KEY,
    order_id     uuid NOT NULL REFERENCES billing.orders (id),
    amount_tiyin bigint NOT NULL CHECK (amount_tiyin > 0),
    reason       text NOT NULL,
    requested_by uuid NOT NULL,
    status       text NOT NULL DEFAULT 'requested' CHECK (status IN ('requested', 'done', 'failed')),
    failure      text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    finished_at  timestamptz,
    CHECK ((status = 'requested') = (finished_at IS NULL)),
    CHECK (failure IS NULL OR status = 'failed')
);
CREATE INDEX refunds_order_idx ON billing.refunds (order_id, created_at DESC);
-- At most one refund per order is running or done.
CREATE UNIQUE INDEX refunds_one_live_idx
    ON billing.refunds (order_id) WHERE status IN ('requested', 'done');
