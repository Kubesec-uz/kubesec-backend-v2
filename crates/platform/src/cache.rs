//! Redis connection.

use secrecy::{ExposeSecret, SecretString};

/// Opens a reconnecting Redis connection.
pub async fn connect(url: &SecretString) -> anyhow::Result<redis::aio::ConnectionManager> {
    let client = redis::Client::open(url.expose_secret())?;
    Ok(client.get_connection_manager().await?)
}
