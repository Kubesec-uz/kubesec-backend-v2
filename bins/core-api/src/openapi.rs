//! The OpenAPI 3.1 document (`api/openapi.json`), merged from every module's router.

use utoipa::OpenApi;
use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};

use platform::error::{FieldError, Problem};

struct BearerAuth;

impl utoipa::Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        let mut http = Http::new(HttpAuthScheme::Bearer);
        http.bearer_format = Some("JWT".to_owned());
        http.description = Some(
            "Keycloak access token (realm `kubesec`). Admin endpoints need the realm role \
             `kubesec-admin` in `realm_access.roles`."
                .to_owned(),
        );
        components.add_security_scheme("bearer", SecurityScheme::Http(http));
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "KubeSec API",
        description = "KubeSec.uz core API (Phase 1). Errors are RFC 9457 `application/problem+json` \
                       (`Problem`). Lists use cursor pagination (`cursor`, `limit` ≤ 100). Money is \
                       integer tiyin. Times are RFC 3339 UTC.",
    ),
    servers((url = "/", description = "Same origin")),
    modifiers(&BearerAuth),
    components(schemas(Problem, FieldError)),
)]
struct ApiDoc;

/// The full document.
pub fn document() -> utoipa::openapi::OpenApi {
    let mut doc = ApiDoc::openapi();
    for module in crate::app::module_routers() {
        doc.merge(module.into_openapi());
    }
    doc
}

/// The document as pretty JSON with a trailing newline (the committed file's format).
pub fn document_json() -> anyhow::Result<String> {
    let mut json = document().to_pretty_json()?;
    json.push('\n');
    Ok(json)
}
