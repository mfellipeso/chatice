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
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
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
        let c = self
            .db
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
        f(&c).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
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
        .route("/admin", get(admin::page))
        .route("/admin/login", post(admin::login))
        .route("/admin/logout", post(admin::logout))
        .route("/admin/users", post(admin::create_user))
        .route("/admin/whatsapp", get(admin::whatsapp))
        .route(
            "/static/theme.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../../static/theme.js"),
            ),
        )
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
const ASSETS: [(&str, &str, &str); 3] = [
    (
        "/static/app.css",
        "text/css; charset=utf-8",
        include_str!("../../static/app.css"),
    ),
    (
        "/static/app.js",
        "text/javascript; charset=utf-8",
        include_str!("../../static/app.js"),
    ),
    (
        "/static/logo.svg",
        "image/svg+xml",
        include_str!("../../static/logo.svg"),
    ),
];

/// A static file compiled into the binary.
fn asset(kind: &'static str, body: &'static str) -> MethodRouter<WebState> {
    get(move || async move { ([(header::CONTENT_TYPE, kind)], body) })
}
