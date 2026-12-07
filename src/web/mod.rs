//! Web adapter (Backend-for-Frontend, RFC 10017): server-rendered pages, session cookies,
//! no tokens in the browser.

mod admin;
pub mod oauth;
mod pages;
mod rest;
mod session;
mod views;

use crate::store::Db;
use crate::whatsapp::link::Link;
use axum::Router;
use axum::extract::RawQuery;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post};
use rusqlite::Connection;
use std::sync::Arc;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub struct WebState {
    pub db: Db,
    /// argon2 hash of ADMIN_PASSWORD; None disables /admin.
    pub admin_hash: Option<Arc<String>>,
    pub link: Link,
    /// Confirmation codes for each channel's bot to send.
    pub whatsapp_out: crate::chat::Outbox,
    pub telegram_out: crate::chat::Outbox,
    pub default_locale: String,
    /// Public base URL: OAuth issuer and resource identifier.
    pub public_url: String,
}

impl WebState {
    /// Runs `f` on the database; a poisoned lock or a store error becomes a 500.
    pub fn with_db<T, E>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, E>,
    ) -> Result<T, Response> {
        crate::store::with(&self.db, f)
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    }
}

pub fn router(state: WebState) -> Router {
    let router = Router::new()
        .route("/", get(pages::home))
        .route("/login", get(pages::login_page).post(pages::login))
        .route("/logout", post(pages::logout))
        .route("/lang/{code}", get(pages::set_lang))
        .route("/shopping", get(pages::shopping_lists))
        .route("/shopping/{id}", get(pages::shopping_list))
        .route("/cards", get(pages::cards))
        .route("/cards/{id}", get(pages::card))
        .route("/balance", get(pages::balance))
        .route("/transactions", get(pages::transactions))
        .route("/pots", get(pages::pots))
        .route("/fixed", get(pages::fixed_bills))
        .route("/wishes", get(pages::wishes))
        .route("/profile", get(pages::profile).post(pages::save_profile))
        .route("/profile/password", post(pages::change_password))
        .route("/profile/confirm", post(pages::confirm_contact))
        .route("/profile/verify", post(pages::verify_contact))
        .route("/admin", get(admin::page))
        .route("/admin/login", post(admin::login))
        .route("/admin/logout", post(admin::logout))
        .route("/admin/users", post(admin::create_user))
        .route("/admin/users/{id}", delete(admin::delete_user))
        .route("/admin/whatsapp", get(admin::whatsapp))
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(oauth::protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::authorization_server),
        )
        .route("/oauth/register", post(oauth::register))
        .route(
            "/oauth/authorize",
            get(oauth::authorize_page).post(oauth::authorize),
        )
        .route("/oauth/token", post(oauth::token))
        .merge(rest::routes());
    let router = ASSETS.iter().fold(router, |r, &(path, kind, body)| {
        r.route(path, asset(kind, body))
    });
    router
        .layer(middleware::from_fn(session::same_origin))
        .with_state(state)
}

/// Static files compiled into the binary: (path, content type, body).
const ASSETS: [(&str, &str, &[u8]); 13] = [
    (
        "/static/app.css",
        "text/css; charset=utf-8",
        include_bytes!("../../static/app.css"),
    ),
    (
        "/static/app.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../../static/app.js"),
    ),
    (
        "/static/logo.svg",
        "image/svg+xml",
        include_bytes!("../../static/logo.svg"),
    ),
    // Home-screen install: manifest and icons.
    (
        "/static/manifest.webmanifest",
        "application/manifest+json",
        include_bytes!("../../static/manifest.webmanifest"),
    ),
    (
        "/static/favicon.svg",
        "image/svg+xml",
        include_bytes!("../../static/favicon.svg"),
    ),
    (
        "/static/icon-32.png",
        "image/png",
        include_bytes!("../../static/icon-32.png"),
    ),
    (
        "/static/icon-192.png",
        "image/png",
        include_bytes!("../../static/icon-192.png"),
    ),
    (
        "/static/icon-512.png",
        "image/png",
        include_bytes!("../../static/icon-512.png"),
    ),
    (
        "/static/icon-maskable-512.png",
        "image/png",
        include_bytes!("../../static/icon-maskable-512.png"),
    ),
    (
        "/static/apple-touch-icon.png",
        "image/png",
        include_bytes!("../../static/apple-touch-icon.png"),
    ),
    // Telegram bot profile photos, offered on /admin.
    (
        "/static/bot-light.png",
        "image/png",
        include_bytes!("../../static/bot-light.png"),
    ),
    (
        "/static/bot-dark.png",
        "image/png",
        include_bytes!("../../static/bot-dark.png"),
    ),
    (
        "/static/bot-green.png",
        "image/png",
        include_bytes!("../../static/bot-green.png"),
    ),
];

/// A static file compiled into the binary. Pages link it as `?v={asset_version()}`, so that URL
/// never changes content and is cached for good; bare URLs (e.g. manifest icons) revalidate.
fn asset(kind: &'static str, body: &'static [u8]) -> MethodRouter<WebState> {
    get(move |RawQuery(q): RawQuery| async move {
        let cache = if q.is_some() {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        (
            [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache)],
            body,
        )
    })
}

/// Short hash of every static file; changes whenever one of them does.
pub fn asset_version() -> &'static str {
    static V: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let all: String = ASSETS
            .iter()
            .map(|a| String::from_utf8_lossy(a.2))
            .collect();
        crate::auth::sha256_hex(&all)[..8].to_string()
    });
    &V
}
