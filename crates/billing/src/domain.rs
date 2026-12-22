//! Billing rules: periods, the subscription derived from paid orders, money formats and the Click
//! signature.

use md5::{Digest as _, Md5};
use platform::vocab::Plan;
use subtle::ConstantTimeEq as _;
use time::{Date, Month, OffsetDateTime};

platform::string_enum! {
    /// Billing period of a price or order.
    pub enum Period {
        /// One calendar month.
        Monthly = "monthly",
        /// One calendar year.
        Yearly = "yearly",
    }
}

platform::string_enum! {
    /// Payment provider.
    pub enum Provider {
        /// Payme (Merchant API).
        Payme = "payme",
        /// Click (SHOP API).
        Click = "click",
    }
}

platform::string_enum! {
    /// Order status. `pending → paid | cancelled`, `paid → refunded`.
    pub enum OrderStatus {
        /// Waiting for payment.
        Pending = "pending",
        /// Paid; counts towards the subscription.
        Paid = "paid",
        /// Payment cancelled or failed before it was performed.
        Cancelled = "cancelled",
        /// Paid, then refunded; no longer counts.
        Refunded = "refunded",
    }
}

platform::string_enum! {
    /// Provider transaction state (spec §7): `created → performed | cancelled`,
    /// `performed → refunded`.
    pub enum TxnState {
        /// Created (Payme 1; Click after prepare).
        Created = "created",
        /// Performed: money taken, access granted (Payme 2; Click after complete).
        Performed = "performed",
        /// Cancelled before perform (Payme -1).
        Cancelled = "cancelled",
        /// Cancelled after perform (Payme -2).
        Refunded = "refunded",
    }
}

platform::string_enum! {
    /// State of a refund that an administrator started: `requested → done | failed`.
    pub enum RefundStatus {
        /// Sent to the provider, or about to be; the outcome is not known yet.
        Requested = "requested",
        /// The provider confirmed it.
        Done = "done",
        /// The provider refused it.
        Failed = "failed",
    }
}

platform::string_enum! {
    /// Why a provider refused a refund, in our words (D-217). A gateway maps the provider's answer
    /// onto one of these and logs the provider's own text; readers get ours, in their language.
    pub enum RefundRefusal {
        /// The merchant's balance at the provider does not cover the refund.
        InsufficientFunds = "insufficient-funds",
        /// The provider no longer refunds this payment: it is too old.
        TooLate = "too-late",
        /// The provider does not refund this payment.
        NotRefundable = "not-refundable",
        /// Any other answer.
        Other = "other",
    }
}

impl TxnState {
    /// Payme `state` number (Merchant API "State" type).
    pub fn payme_code(self) -> i32 {
        match self {
            Self::Created => 1,
            Self::Performed => 2,
            Self::Cancelled => -1,
            Self::Refunded => -2,
        }
    }
}

/// Payme cancels a created transaction that is not performed within 12 hours of its creation in
/// Payme Business: 43 200 000 ms (Merchant API, CreateTransaction).
pub const PAYME_TIMEOUT_MS: i64 = 43_200_000;

/// Payme cancel reason "cancelled by timeout" (Merchant API "Reason" type).
pub const PAYME_REASON_TIMEOUT: i32 = 4;

/// The paid plan of an order (orders never sell `free`).
pub fn paid_plan(plan: Plan) -> bool {
    plan != Plan::Free
}

fn add_months(at: OffsetDateTime, months: u32) -> OffsetDateTime {
    let date = at.date();
    let total = date.year() * 12 + i32::from(u8::from(date.month())) - 1 + months as i32;
    let year = total.div_euclid(12);
    let month = Month::try_from(u8::try_from(total.rem_euclid(12) + 1).unwrap_or(1))
        .unwrap_or(Month::January);
    let last = time::util::days_in_month(month, year);
    let day = date.day().min(last);
    Date::from_calendar_date(year, month, day)
        .map(|d| at.replace_date(d))
        .unwrap_or(at)
}

/// End of a period that starts at `start`: the same day and time one month or one year later
/// (clamped to the month's last day, e.g. 31 January → 28/29 February).
pub fn period_end(start: OffsetDateTime, period: Period) -> OffsetDateTime {
    match period {
        Period::Monthly => add_months(start, 1),
        Period::Yearly => add_months(start, 12),
    }
}

/// A paid order as the subscription sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaidOrder {
    /// When it was paid.
    pub paid_at: OffsetDateTime,
    /// Plan bought.
    pub plan: Plan,
    /// Period bought.
    pub period: Period,
}

/// The subscription that paid orders add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Derived {
    /// Plan of the latest paid order.
    pub plan: Plan,
    /// Period of the latest paid order.
    pub period: Period,
    /// End of the paid time.
    pub current_period_end: OffsetDateTime,
}

/// Replays paid (not refunded) orders in payment order: each adds its period after the later of
/// its payment time and the end so far, and sets the plan. Refunds therefore just drop an order
/// from the input. `None` without paid orders.
pub fn replay(orders: &[PaidOrder]) -> Option<Derived> {
    let mut sorted = orders.to_vec();
    sorted.sort_by_key(|o| o.paid_at);
    let mut out: Option<Derived> = None;
    for order in sorted {
        let start = match out {
            Some(d) if d.current_period_end > order.paid_at => d.current_period_end,
            _ => order.paid_at,
        };
        out = Some(Derived {
            plan: order.plan,
            period: order.period,
            current_period_end: period_end(start, order.period),
        });
    }
    out
}

/// The plan a user has at `now`.
pub fn effective_plan(subscription: Option<&Derived>, now: OffsetDateTime) -> Plan {
    match subscription {
        Some(d) if d.current_period_end > now => d.plan,
        _ => Plan::Free,
    }
}

/// Parses a Click amount in soums ("1000", "1000.5", "1000.50") into tiyin. `None` for anything
/// else (signs, exponents, more than two decimals, overflow).
pub fn soums_to_tiyin(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    let (whole, fraction) = match raw.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (raw, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 2
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole: i64 = whole.parse().ok()?;
    let cents: i64 = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<i64>().ok()? * 10,
        _ => fraction.parse().ok()?,
    };
    whole.checked_mul(100)?.checked_add(cents)
}

/// Fields of a Click request that the signature covers.
#[derive(Debug, Clone, Copy)]
pub struct ClickSigned<'a> {
    /// `click_trans_id`.
    pub click_trans_id: &'a str,
    /// `service_id`.
    pub service_id: &'a str,
    /// `merchant_trans_id`.
    pub merchant_trans_id: &'a str,
    /// `merchant_prepare_id` (Complete only).
    pub merchant_prepare_id: Option<&'a str>,
    /// `amount`, exactly as sent.
    pub amount: &'a str,
    /// `action`.
    pub action: &'a str,
    /// `sign_time`, exactly as sent.
    pub sign_time: &'a str,
}

/// `md5(click_trans_id + service_id + secret_key + merchant_trans_id + [merchant_prepare_id] +
/// amount + action + sign_time)` in lower-case hex, as in Click's reference implementation
/// (`click-integration-php`, `BasicPaymentsErrors::request_check`).
pub fn click_sign(fields: &ClickSigned<'_>, secret_key: &str) -> String {
    let mut md5 = Md5::new();
    for part in [
        fields.click_trans_id,
        fields.service_id,
        secret_key,
        fields.merchant_trans_id,
        fields.merchant_prepare_id.unwrap_or(""),
        fields.amount,
        fields.action,
        fields.sign_time,
    ] {
        md5.update(part.as_bytes());
    }
    hex::encode(md5.finalize())
}

/// Compares a received signature with the expected one in constant time (case-insensitive hex).
pub fn click_sign_matches(fields: &ClickSigned<'_>, secret_key: &str, received: &str) -> bool {
    let expected = click_sign(fields, secret_key);
    let received = received.trim().to_ascii_lowercase();
    expected.as_bytes().ct_eq(received.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn periods_add_calendar_months_and_clamp() {
        assert_eq!(
            period_end(datetime!(2026-01-31 10:00 UTC), Period::Monthly),
            datetime!(2026-02-28 10:00 UTC)
        );
        assert_eq!(
            period_end(datetime!(2028-01-31 10:00 UTC), Period::Monthly),
            datetime!(2028-02-29 10:00 UTC)
        );
        assert_eq!(
            period_end(datetime!(2026-12-15 08:30 UTC), Period::Monthly),
            datetime!(2027-01-15 08:30 UTC)
        );
        assert_eq!(
            period_end(datetime!(2028-02-29 00:00 UTC), Period::Yearly),
            datetime!(2029-02-28 00:00 UTC)
        );
    }

    #[test]
    fn replay_extends_back_to_back_and_restarts_after_a_gap() {
        let a = PaidOrder {
            paid_at: datetime!(2026-01-10 00:00 UTC),
            plan: Plan::Pro,
            period: Period::Monthly,
        };
        let b = PaidOrder {
            paid_at: datetime!(2026-01-20 00:00 UTC),
            plan: Plan::Pro,
            period: Period::Monthly,
        };
        let late = PaidOrder {
            paid_at: datetime!(2026-06-01 00:00 UTC),
            plan: Plan::Team,
            period: Period::Yearly,
        };
        assert_eq!(replay(&[]), None);
        // b starts when a ends.
        assert_eq!(
            replay(&[b, a]).map(|d| d.current_period_end),
            Some(datetime!(2026-03-10 00:00 UTC))
        );
        // After a gap the next order starts at its payment; the plan follows the latest order.
        let d = replay(&[a, b, late]).unwrap();
        assert_eq!(d.plan, Plan::Team);
        assert_eq!(d.period, Period::Yearly);
        assert_eq!(d.current_period_end, datetime!(2027-06-01 00:00 UTC));
        // Refund of b = replay without b.
        assert_eq!(
            replay(&[a]).map(|d| d.current_period_end),
            Some(datetime!(2026-02-10 00:00 UTC))
        );
    }

    #[test]
    fn effective_plan_is_free_after_the_end() {
        let d = replay(&[PaidOrder {
            paid_at: datetime!(2026-01-10 00:00 UTC),
            plan: Plan::Pro,
            period: Period::Monthly,
        }]);
        assert_eq!(
            effective_plan(d.as_ref(), datetime!(2026-02-09 23:59 UTC)),
            Plan::Pro
        );
        assert_eq!(
            effective_plan(d.as_ref(), datetime!(2026-02-10 00:00 UTC)),
            Plan::Free
        );
        assert_eq!(
            effective_plan(None, datetime!(2026-02-10 00:00 UTC)),
            Plan::Free
        );
    }

    #[test]
    fn click_amounts_parse_to_tiyin() {
        assert_eq!(soums_to_tiyin("1000"), Some(100_000));
        assert_eq!(soums_to_tiyin("1000.5"), Some(100_050));
        assert_eq!(soums_to_tiyin("1000.05"), Some(100_005));
        assert_eq!(soums_to_tiyin(" 1.00 "), Some(100));
        for bad in [
            "",
            ".5",
            "1.005",
            "-1",
            "+1",
            "1e3",
            "1,00",
            "1.",
            "x",
            "99999999999999999999",
        ] {
            assert_eq!(soums_to_tiyin(bad), None, "{bad}");
        }
    }

    #[test]
    fn click_sign_follows_the_reference_field_order() {
        let fields = ClickSigned {
            click_trans_id: "1",
            service_id: "2",
            merchant_trans_id: "3",
            merchant_prepare_id: None,
            amount: "1000.00",
            action: "0",
            sign_time: "2026-12-15 10:00:00",
        };
        // md5("12" + "secret" + "3" + "" + "1000.00" + "0" + "2026-12-15 10:00:00")
        let mut md5 = Md5::new();
        md5.update(b"12secret31000.0002026-12-15 10:00:00");
        let expected = hex::encode(md5.finalize());
        assert_eq!(click_sign(&fields, "secret"), expected);
        assert!(click_sign_matches(
            &fields,
            "secret",
            &expected.to_uppercase()
        ));
        assert!(!click_sign_matches(&fields, "other", &expected));
        let complete = ClickSigned {
            merchant_prepare_id: Some("77"),
            action: "1",
            ..fields
        };
        let mut md5 = Md5::new();
        md5.update(b"12secret3771000.0012026-12-15 10:00:00");
        assert_eq!(click_sign(&complete, "secret"), hex::encode(md5.finalize()));
    }
}
