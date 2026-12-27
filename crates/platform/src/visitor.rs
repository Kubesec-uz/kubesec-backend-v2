//! Whose request it is when nobody is signed in (step 22). core-api sees the web app's address,
//! and its public hostname takes any header from anybody. So the web app names the visitor's
//! address and proves that it is the web app (`KUBESEC_WEB_SECRET`); without the proof the address
//! is only something somebody wrote, and does not count.

use std::net::IpAddr;

use axum::http::HeaderMap;
use secrecy::{ExposeSecret as _, SecretString};
use subtle::ConstantTimeEq as _;

/// The visitor's address, as the web app names it.
pub const VISITOR_HEADER: &str = "x-kubesec-visitor";
/// The proof that the web app wrote [`VISITOR_HEADER`]: `KUBESEC_WEB_SECRET`.
pub const WEB_SECRET_HEADER: &str = "x-kubesec-web-secret";

/// The visitor's address, when the web app vouches for it: IPv4 whole, IPv6 by its /64 (what one
/// subscriber gets), as HAProxy counts.
pub fn visitor(headers: &HeaderMap, secret: Option<&SecretString>) -> Option<IpAddr> {
    let shown = headers.get(WEB_SECRET_HEADER)?.as_bytes();
    if !bool::from(shown.ct_eq(secret?.expose_secret().as_bytes())) {
        return None;
    }
    let address: IpAddr = headers
        .get(VISITOR_HEADER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(match address.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::from([a, b, c, d, 0, 0, 0, 0])
        }
        v4 => v4,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SECRET: &str = "the-web-apps-own-secret-32-chars";

    fn seen(secret: Option<&str>, address: &str) -> Option<String> {
        let mut headers = HeaderMap::new();
        if let Some(secret) = secret {
            headers.insert(WEB_SECRET_HEADER, secret.parse().unwrap());
        }
        headers.insert(VISITOR_HEADER, address.parse().unwrap());
        let ours = SecretString::from(SECRET);
        visitor(&headers, Some(&ours)).map(|address| address.to_string())
    }

    #[test]
    fn an_address_counts_only_with_the_web_apps_secret() {
        for (address, counted) in [
            ("192.0.2.7", "192.0.2.7"),
            ("::ffff:192.0.2.7", "192.0.2.7"),
            // One subscriber's IPv6 addresses are one visitor.
            ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::"),
        ] {
            assert_eq!(seen(Some(SECRET), address).as_deref(), Some(counted));
        }
        for (secret, address) in [
            (None, "192.0.2.7"),
            (Some("guess"), "192.0.2.7"),
            (Some(""), "192.0.2.7"),
            (Some(SECRET), "not an address"),
        ] {
            assert_eq!(seen(secret, address), None, "{secret:?} {address}");
        }
        // A server without the secret trusts nobody, not even an empty one.
        let mut headers = HeaderMap::new();
        headers.insert(WEB_SECRET_HEADER, "".parse().unwrap());
        headers.insert(VISITOR_HEADER, "192.0.2.7".parse().unwrap());
        assert_eq!(visitor(&headers, None), None);
    }
}
