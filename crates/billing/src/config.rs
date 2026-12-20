//! Billing and provider settings. With billing disabled (the default), checkout and the provider
//! webhooks are not served at all. A provider whose settings are absent is disabled: its webhook
//! answers 503 and checkout refuses it.

use platform::config::{ConfigError, parse_or, required, secret, var};
use secrecy::SecretString;

const PAYME_PRODUCTION: &str = "https://checkout.paycom.uz";

/// Payme Merchant API settings.
#[derive(Debug, Clone)]
pub struct PaymeConfig {
    /// Merchant (web cash register) id, `m` in checkout links (`KUBESEC_PAYME_MERCHANT_ID`).
    pub merchant_id: String,
    /// Basic-auth login Payme uses on our endpoint; issued by Payme Business support
    /// (`KUBESEC_PAYME_LOGIN`).
    pub login: String,
    /// Basic-auth password: the cash register key, or `TEST_KEY` in the sandbox
    /// (`KUBESEC_PAYME_KEY`).
    pub key: SecretString,
    /// Checkout host (`KUBESEC_PAYME_CHECKOUT_URL`, default `https://checkout.paycom.uz`;
    /// sandbox `https://test.paycom.uz`).
    pub checkout_url: String,
}

impl PaymeConfig {
    /// `None` when `KUBESEC_PAYME_MERCHANT_ID` is unset.
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        let Some(merchant_id) = var("KUBESEC_PAYME_MERCHANT_ID")? else {
            return Ok(None);
        };
        Ok(Some(Self {
            merchant_id,
            login: required("KUBESEC_PAYME_LOGIN")?,
            key: secret("KUBESEC_PAYME_KEY")?,
            checkout_url: var("KUBESEC_PAYME_CHECKOUT_URL")?
                .unwrap_or_else(|| PAYME_PRODUCTION.to_owned())
                .trim_end_matches('/')
                .to_owned(),
        }))
    }
}

/// Click SHOP API settings.
#[derive(Debug, Clone)]
pub struct ClickConfig {
    /// Service id (`KUBESEC_CLICK_SERVICE_ID`); requests for another service are rejected.
    pub service_id: String,
    /// Merchant id (`KUBESEC_CLICK_MERCHANT_ID`), for checkout links.
    pub merchant_id: String,
    /// Secret key used in `sign_string` (`KUBESEC_CLICK_SECRET_KEY`).
    pub secret_key: SecretString,
    /// Checkout link template (`KUBESEC_CLICK_CHECKOUT_URL_TEMPLATE`) with the placeholders
    /// `{service_id}`, `{merchant_id}`, `{amount}` (soums), `{order_id}` and `{return_url}`
    /// (URL-encoded). Unset: Click checkout is refused, because the link format could not be
    /// verified (docs/decisions.md).
    pub checkout_url_template: Option<String>,
}

impl ClickConfig {
    /// `None` when `KUBESEC_CLICK_SERVICE_ID` is unset.
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        let Some(service_id) = var("KUBESEC_CLICK_SERVICE_ID")? else {
            return Ok(None);
        };
        Ok(Some(Self {
            service_id,
            merchant_id: required("KUBESEC_CLICK_MERCHANT_ID")?,
            secret_key: secret("KUBESEC_CLICK_SECRET_KEY")?,
            checkout_url_template: var("KUBESEC_CLICK_CHECKOUT_URL_TEMPLATE")?,
        }))
    }
}

/// Billing settings.
#[derive(Debug, Clone, Default)]
pub struct BillingConfig {
    /// Whether this deployment sells plans (`KUBESEC_BILLING_ENABLED`, default `false`). Without
    /// it, checkout and the provider webhooks answer 404 like any unknown path; plans, the
    /// user's orders and subscription stay readable (docs/decisions.md D-118).
    pub enabled: bool,
    /// Payme; `None` disables it.
    pub payme: Option<PaymeConfig>,
    /// Click; `None` disables it.
    pub click: Option<ClickConfig>,
    /// Where providers send the buyer back: `{public_web_url}/checkout/{order_id}`.
    pub public_web_url: String,
    /// Test payments only (`KUBESEC_BILLING_SANDBOX=true`): administrators can refund, and no
    /// provider is contacted for it. Refused together with Payme's production checkout.
    pub sandbox: bool,
}

/// Refuses the sandbox mode when real money can be paid: a refund would then only be on paper.
fn check_sandbox(sandbox: bool, payme: Option<&PaymeConfig>) -> Result<(), ConfigError> {
    let production = payme.is_some_and(|p| p.checkout_url == PAYME_PRODUCTION);
    if sandbox && production {
        return Err(ConfigError::Invalid {
            name: "KUBESEC_BILLING_SANDBOX".to_owned(),
            reason: format!("must be false while Payme checkout is {PAYME_PRODUCTION}"),
        });
    }
    Ok(())
}

impl BillingConfig {
    /// Reads both providers. `public_web_url` comes from the shared config.
    pub fn from_env(public_web_url: &str) -> Result<Self, ConfigError> {
        let payme = PaymeConfig::from_env()?;
        let sandbox = parse_or("KUBESEC_BILLING_SANDBOX", false)?;
        check_sandbox(sandbox, payme.as_ref())?;
        Ok(Self {
            enabled: parse_or("KUBESEC_BILLING_ENABLED", false)?,
            payme,
            sandbox,
            click: ClickConfig::from_env()?,
            public_web_url: public_web_url.trim_end_matches('/').to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_refunds_are_refused_with_real_payments() {
        let payme = |checkout_url: &str| PaymeConfig {
            merchant_id: "m".to_owned(),
            login: "l".to_owned(),
            key: "k".to_owned().into(),
            checkout_url: checkout_url.to_owned(),
        };
        let test = payme("https://test.paycom.uz");
        let production = payme(PAYME_PRODUCTION);
        assert!(check_sandbox(true, Some(&test)).is_ok());
        assert!(check_sandbox(true, None).is_ok());
        assert!(check_sandbox(false, Some(&production)).is_ok());
        assert!(check_sandbox(true, Some(&production)).is_err());
    }
}
