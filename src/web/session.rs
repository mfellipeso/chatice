//! Session cookie handling and CSRF defense.

use super::WebState;
use crate::store::sessions::{self, Subject};
use crate::store::users::User;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};

/// Opens a session for `subject` and redirects to `to` with its cookie.
pub fn start(
    state: &WebState,
    subject: Subject,
    ttl_hours: i64,
    to: &str,
) -> Result<Response, Response> {
    let token = state.with_db(|c| sessions::create(c, subject, ttl_hours))?;
    Ok(super::pages::see_other(
        to,
        Some(set_cookie(state, &token, ttl_hours)),
    ))
}

/// Over https (or on localhost, which browsers treat as secure) the cookie uses the `__Host-`
/// prefix (Secure, Path=/ and no Domain enforced by the browser). Plain http elsewhere (e.g. a
/// Tailscale host, already encrypted by WireGuard) cannot carry Secure cookies, so it gets a
/// plain name without Secure.
fn secure(state: &WebState) -> bool {
    let u = state.public_url.as_str();
    u.starts_with("https://")
        || ["http://localhost", "http://127.0.0.1"]
            .iter()
            .any(|p| u == *p || u.starts_with(&format!("{p}:")) || u.starts_with(&format!("{p}/")))
}

pub fn cookie_name(state: &WebState) -> &'static str {
    if secure(state) {
        "__Host-chatice"
    } else {
        "chatice"
    }
}
pub const USER_TTL_HOURS: i64 = 24 * 30;
pub const ADMIN_TTL_HOURS: i64 = 12;

pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

fn attrs(state: &WebState) -> &'static str {
    if secure(state) {
        "; Path=/; HttpOnly; Secure; SameSite=Strict"
    } else {
        "; Path=/; HttpOnly; SameSite=Strict"
    }
}

pub fn set_cookie(state: &WebState, token: &str, ttl_hours: i64) -> String {
    format!(
        "{}={token}{}; Max-Age={}",
        cookie_name(state),
        attrs(state),
        ttl_hours * 3600
    )
}

pub fn clear_cookie(state: &WebState) -> String {
    format!("{}={}; Max-Age=0", cookie_name(state), attrs(state))
}

/// The logged-in household user, or a redirect to the login page.
pub fn user(state: &WebState, headers: &HeaderMap) -> Result<(String, User), Response> {
    cookie(headers, cookie_name(state))
        .and_then(|token| {
            let user = state.with_db(|c| sessions::user(c, &token)).ok()??;
            Some((token, user))
        })
        .ok_or_else(|| Redirect::to("/login").into_response())
}

pub fn is_admin(state: &WebState, headers: &HeaderMap) -> bool {
    cookie(headers, cookie_name(state)).is_some_and(|token| {
        state.with_db(|c| sessions::lookup(c, &token)).ok() == Some(Some(Subject::Admin))
    })
}

/// Rejects cross-site state-changing requests (SameSite=Strict is the first line; this is
/// the second): Sec-Fetch-Site must not be cross-site and Origin, when sent, must match Host.
/// The OAuth token and registration endpoints are called by other sites by design and use no cookie.
pub async fn same_origin(req: Request, next: Next) -> Response {
    let machine_endpoint = matches!(req.uri().path(), "/oauth/token" | "/oauth/register");
    if req.method() != axum::http::Method::GET && !machine_endpoint {
        let h = req.headers();
        let cross_site = h.get("sec-fetch-site").is_some_and(|v| v == "cross-site");
        let host = h.get(header::HOST).and_then(|v| v.to_str().ok());
        let foreign_origin = h
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|o| o.split_once("://").map(|(_, a)| a) != host);
        if cross_site || foreign_origin {
            tracing::warn!(cross_site, foreign_origin, "cross-site request blocked");
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(req).await
}
