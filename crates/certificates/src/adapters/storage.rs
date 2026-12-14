//! PDF storage in S3-compatible object storage (MinIO in development).

use std::time::Duration;

use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::path::Path;
use object_store::signer::{Method, Signer as _};
use object_store::{Attribute, Attributes, ObjectStore as _, PutOptions, PutPayload};
use platform::config::S3Config;
use secrecy::ExposeSecret as _;

use crate::app::PdfStore;

/// How long a download link stays valid.
pub const DOWNLOAD_URL_TTL: Duration = Duration::from_secs(3600);

/// PDFs in an S3 bucket. Uploads go to the internal endpoint; download links are signed for the
/// public endpoint, because the signature covers the host.
#[derive(Debug)]
pub struct S3PdfStore {
    upload: AmazonS3,
    public: AmazonS3,
}

fn client(config: &S3Config, endpoint: &str) -> anyhow::Result<AmazonS3> {
    Ok(AmazonS3Builder::new()
        .with_endpoint(endpoint)
        .with_allow_http(endpoint.starts_with("http://"))
        .with_virtual_hosted_style_request(false)
        .with_region(&config.region)
        .with_bucket_name(&config.bucket)
        .with_access_key_id(&config.access_key)
        .with_secret_access_key(config.secret_key.expose_secret())
        .build()?)
}

impl S3PdfStore {
    /// Store for the configured bucket.
    pub fn new(config: &S3Config) -> anyhow::Result<Self> {
        Ok(Self {
            upload: client(config, &config.endpoint)?,
            public: client(config, &config.public_endpoint)?,
        })
    }
}

#[async_trait::async_trait]
impl PdfStore for S3PdfStore {
    async fn put(&self, key: &str, pdf: Vec<u8>) -> anyhow::Result<()> {
        let mut attributes = Attributes::new();
        attributes.insert(Attribute::ContentType, "application/pdf".into());
        let options = PutOptions {
            attributes,
            ..Default::default()
        };
        self.upload
            .put_opts(&Path::from(key), PutPayload::from(pdf), options)
            .await?;
        Ok(())
    }

    async fn download_url(&self, key: &str) -> anyhow::Result<String> {
        let url = self
            .public
            .signed_url(Method::GET, &Path::from(key), DOWNLOAD_URL_TTL)
            .await?;
        Ok(url.to_string())
    }
}
