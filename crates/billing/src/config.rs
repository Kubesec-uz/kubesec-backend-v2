//! Provider settings. A provider whose settings are absent is disabled: its webhook answers 503
//! and checkout refuses it.

use platform::config::{ConfigError, required, secret, var};
use secrecy::SecretString;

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
                .unwrap_or_else(|| "https://checkout.paycom.uz".to_owned())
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
    /// Payme; `None` disables it.
    pub payme: Option<PaymeConfig>,
    /// Click; `None` disables it.
    pub click: Option<ClickConfig>,
    /// Where providers send the buyer back: `{public_web_url}/checkout/{order_id}`.
    pub public_web_url: String,
}

impl BillingConfig {
    /// Reads both providers. `public_web_url` comes from the shared config.
    pub fn from_env(public_web_url: &str) -> Result<Self, ConfigError> {
        Ok(Self {
            payme: PaymeConfig::from_env()?,
            click: ClickConfig::from_env()?,
            public_web_url: public_web_url.trim_end_matches('/').to_owned(),
        })
    }
}
