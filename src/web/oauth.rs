//! OAuth 2.1 authorization server for MCP clients (and the HTTP API): metadata (RFC 8414,
//! RFC 9728), dynamic client registration (RFC 7591), authorization code + PKCE S256 only,
//! public clients. Tokens act as the household user who approved the consent screen.

use super::WebState;
use super::session;
use super::views::{ConsentPage, Tr, render};
use crate::store::{oauth, users};
use axum::extract::{Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Form, Json, Router};
use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Digest;
use tracing::{Instrument, info, warn};

fn resource_metadata_url(state: &WebState) -> String {
    format!("{}/.well-known/oauth-protected-resource", state.public_url)
}

/// RFC 9728 protected resource metadata.
pub async fn protected_resource(State(state): State<WebState>) -> Json<Value> {
    Json(json!({
        "resource": format!("{}/mcp", state.public_url),
        "authorization_servers": [state.public_url],
        "bearer_methods_supported": ["header"],
    }))
}

/// RFC 8414 authorization server metadata.
pub async fn authorization_server(State(state): State<WebState>) -> Json<Value> {
    let base = &state.public_url;
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
    }))
}

fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    (
        status,
        Json(json!({"error": error, "error_description": description})),
    )
        .into_response()
}

/// https anywhere; plain http only on loopback (native apps); custom schemes for desktop apps.
fn acceptable_redirect(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    match scheme {
        "https" => !host.is_empty(),
        "http" => matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        s => {
            s.contains('.')
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        }
    }
}

#[derive(Deserialize)]
pub struct Registration {
    #[serde(default)]
    redirect_uris: Vec<String>,
    client_name: Option<String>,
}

/// RFC 7591 dynamic client registration (public clients).
pub async fn register(State(state): State<WebState>, Json(r): Json<Registration>) -> Response {
    if r.redirect_uris.is_empty() || !r.redirect_uris.iter().all(|u| acceptable_redirect(u)) {
        return oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "redirect_uris must be https or loopback http",
        );
    }
    let name = r
        .client_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("MCP client");
    let name: String = name.chars().take(80).collect();
    let id = match state
        .db
        .lock()
        .map(|c| oauth::register_client(&c, &name, &r.redirect_uris))
    {
        Ok(Ok(id)) => id,
        _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    info!(client = %name, "oauth client registered");
    let body = json!({
        "client_id": id,
        "client_name": name,
        "redirect_uris": r.redirect_uris,
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
    });
    (StatusCode::CREATED, Json(body)).into_response()
}

#[derive(Deserialize, Clone)]
pub struct AuthorizeParams {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    state: Option<String>,
    decision: Option<String>,
}

/// A validated request: (client name, client id, redirect uri, challenge).
type Checked = (String, String, String, String);

fn check(state: &WebState, p: &AuthorizeParams) -> Result<Checked, Response> {
    let bad =
        |m: &str| Err((StatusCode::BAD_REQUEST, format!("invalid_request: {m}")).into_response());
    let client = p.client_id.as_deref().and_then(|id| {
        state
            .db
            .lock()
            .ok()
            .and_then(|c| oauth::client(&c, id).ok().flatten())
    });
    let Some(client) = client else {
        return bad("unknown client_id");
    };
    let Some(redirect) = p
        .redirect_uri
        .clone()
        .filter(|r| client.redirect_uris.contains(r))
    else {
        return bad("redirect_uri is not registered for this client");
    };
    if p.response_type.as_deref() != Some("code") {
        return bad("response_type must be code");
    }
    let Some(challenge) = p
        .code_challenge
        .clone()
        .filter(|c| (43..=128).contains(&c.len()))
    else {
        return bad("code_challenge is required");
    };
    if p.code_challenge_method.as_deref() != Some("S256") {
        return bad("code_challenge_method must be S256");
    }
    Ok((client.name, client.id, redirect, challenge))
}

fn redirect_with(uri: &str, params: &[(&str, &str)], state: Option<&str>) -> Response {
    let mut pairs: Vec<(&str, &str)> = params.to_vec();
    if let Some(s) = state {
        pairs.push(("state", s));
    }
    let query = serde_urlencoded::to_string(&pairs).unwrap_or_default();
    let sep = if uri.contains('?') { '&' } else { '?' };
    Redirect::to(&format!("{uri}{sep}{query}")).into_response()
}

/// Consent screen; signs the user in first.
pub async fn authorize_page(
    State(state): State<WebState>,
    headers: axum::http::HeaderMap,
    uri: axum::http::Uri,
    Query(p): Query<AuthorizeParams>,
) -> Response {
    let (client_name, ..) = match check(&state, &p) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let user = match session::user(&state, &headers) {
        Ok((_, u)) => u,
        Err(_) => {
            let next = uri.path_and_query().map(|pq| pq.as_str()).unwrap_or("/");
            let q = serde_urlencoded::to_string([("next", next)]).unwrap_or_default();
            return Redirect::to(&format!("/login?{q}")).into_response();
        }
    };
    let fields = [
        ("response_type", p.response_type),
        ("client_id", p.client_id),
        ("redirect_uri", p.redirect_uri),
        ("code_challenge", p.code_challenge),
        ("code_challenge_method", p.code_challenge_method),
        ("state", p.state),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| (k, v)))
    .collect();
    let page = ConsentPage {
        tr: Tr::new(&user.locale),
        nav: "user",
        client_name,
        user_name: user.display_name,
        fields,
    };
    render(StatusCode::OK, page)
}

pub async fn authorize(
    State(state): State<WebState>,
    headers: axum::http::HeaderMap,
    Form(p): Form<AuthorizeParams>,
) -> Response {
    let (_, client_id, redirect, challenge) = match check(&state, &p) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let user = match session::user(&state, &headers) {
        Ok((_, u)) => u,
        Err(r) => return r,
    };
    if p.decision.as_deref() != Some("approve") {
        info!(user = %user.username, "oauth consent denied");
        return redirect_with(&redirect, &[("error", "access_denied")], p.state.as_deref());
    }
    let code = match state.db.lock().map(|c| {
        oauth::create_code(
            &c,
            &client_id,
            user.id,
            &redirect,
            &challenge,
            oauth::CODE_TTL_MINUTES,
        )
    }) {
        Ok(Ok(code)) => code,
        _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    info!(user = %user.username, "oauth consent approved");
    redirect_with(&redirect, &[("code", &code)], p.state.as_deref())
}

#[derive(Deserialize)]
pub struct TokenForm {
    grant_type: String,
    code: Option<String>,
    redirect_uri: Option<String>,
    client_id: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

fn s256(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()))
}

pub async fn token(State(state): State<WebState>, Form(f): Form<TokenForm>) -> Response {
    let invalid = |d: &str| oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", d);
    let Ok(c) = state.db.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let client_id = f.client_id.unwrap_or_default();
    let issued = match f.grant_type.as_str() {
        "authorization_code" => {
            let Ok(Some(grant)) = oauth::take_code(&c, f.code.as_deref().unwrap_or("")) else {
                return invalid("unknown, used or expired code");
            };
            let verifier_ok = f
                .code_verifier
                .as_deref()
                .is_some_and(|v| s256(v) == grant.challenge);
            if grant.client_id != client_id
                || f.redirect_uri.as_deref() != Some(grant.redirect_uri.as_str())
                || !verifier_ok
            {
                warn!("oauth code exchange rejected");
                return invalid("code does not match client, redirect_uri or code_verifier");
            }
            oauth::issue_tokens(&c, &client_id, grant.user_id)
        }
        "refresh_token" => {
            match oauth::refresh(&c, f.refresh_token.as_deref().unwrap_or(""), &client_id) {
                Ok(Some(t)) => Ok(t),
                Ok(None) => return invalid("unknown, used or expired refresh token"),
                Err(e) => Err(e),
            }
        }
        _ => {
            return oauth_error(
                StatusCode::BAD_REQUEST,
                "unsupported_grant_type",
                "use authorization_code or refresh_token",
            );
        }
    };
    let Ok(t) = issued else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    info!(grant = %f.grant_type, "oauth tokens issued");
    let body = json!({
        "access_token": t.access,
        "token_type": "Bearer",
        "expires_in": oauth::ACCESS_TTL_MINUTES * 60,
        "refresh_token": t.refresh,
    });
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// Requires a bearer access token; the request runs as its user (an `Extension<User>`),
/// and every log line inside carries `user`.
async fn bearer(State(state): State<WebState>, mut req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    let user = token.and_then(|t| {
        let c = state.db.lock().ok()?;
        let id = oauth::access_user(&c, t).ok()??;
        users::get(&c, id).ok()?
    });
    let Some(user) = user else {
        let challenge = format!(
            "Bearer resource_metadata=\"{}\"",
            resource_metadata_url(&state)
        );
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, challenge)],
        )
            .into_response();
    };
    let span = tracing::info_span!("caller", user = %user.username);
    req.extensions_mut().insert(user);
    next.run(req).instrument(span).await
}

/// Puts every route of `router` behind OAuth bearer tokens.
pub fn protect(router: Router, state: WebState) -> Router {
    router.layer(middleware::from_fn_with_state(state, bearer))
}
