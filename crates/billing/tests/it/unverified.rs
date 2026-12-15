//! Protocol details that could not be verified against official documentation overnight.
//! Each test fails on purpose and says what a person must check; remove a test (and fix the code
//! if needed) once its point is confirmed. Run with `cargo test -p billing --test it unverified:: --
//! --ignored`. See docs/decisions.md D-06, D-36–D-39 and docs/REPORT-overnight.md.
#![allow(clippy::panic)]

#[test]
#[ignore = "verify the Click SHOP API against docs.click.uz/shop-api/requests and /shop-api/errors"]
fn click_shop_api_matches_the_official_docs() {
    panic!(
        "Implemented from Click's reference code (click-integration-php 1ca66fe), not the docs. Check: \
         (1) Click sends application/x-www-form-urlencoded and expects a JSON answer; \
         (2) sign_string = md5(click_trans_id + service_id + SECRET_KEY + merchant_trans_id + \
         [merchant_prepare_id on Complete] + amount + action + sign_time), amount exactly as sent; \
         (3) error codes and notes -1, -2, -3, -4, -5, -6, -8, -9 and what -7 is for (not used here); \
         (4) amount is in soums with up to 2 decimals; \
         (5) merchant_prepare_id / merchant_confirm_id may be integers (we send a bigint sequence); \
         (6) a repeated Complete for an already performed transaction: we answer 0 again, the \
         reference answers -4; (7) a second Prepare for the same order replaces the first; \
         (8) Click's source IP addresses for an ingress allow-list."
    );
}

#[test]
#[ignore = "set KUBESEC_CLICK_CHECKOUT_URL_TEMPLATE from Click's payment button docs"]
fn click_checkout_link_format_is_configured() {
    panic!(
        "The Click payment page URL and its parameter names could not be verified, so checkout \
         builds the link from KUBESEC_CLICK_CHECKOUT_URL_TEMPLATE ({{service_id}}, {{merchant_id}}, \
         {{amount}} in soums, {{order_id}}, {{return_url}}). Until it is set, Click checkout \
         answers 503. Take the format from docs.click.uz/click-button."
    );
}

#[test]
#[ignore = "confirm the open Payme points with Payme Business support or the sandbox"]
fn payme_open_points_are_confirmed() {
    panic!(
        "Verified from developer.help.paycom.uz: methods, params, results, states, reasons, \
         general errors, 12 h timeout, HTTP 200 for errors, checkout GET format. Still to confirm: \
         (1) the Basic-auth login (KUBESEC_PAYME_LOGIN) issued by Payme support; \
         (2) base64 variant of the checkout link (we use standard with padding); \
         (3) account errors: we use -31050 (order not found) and -31051 (order not payable) \
         from the documented -31050..-31099 range; (4) CancelTransaction after perform is always \
         accepted as a refund (-31007 is never returned) — a product decision; \
         (5) a new CreateTransaction whose `time` is already older than 12 h is accepted and then \
         times out on Perform; (6) fiscal data (`detail` in CheckPerformTransaction, \
         SetFiscalData) is not implemented — spec §11 question 4; \
         (7) Payme's source IPs 185.234.113.1–15 must be allow-listed at the ingress; \
         (8) run the Payme sandbox (test.paycom.uz) against a deployed endpoint."
    );
}
