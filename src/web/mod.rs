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
use axum::http::header;
use axum::middleware;
use axum::routing::{MethodRouter, get, patch, post};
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

pub fn router(state: WebState) -> Router {
    Router::new()
        .route("/", get(pages::home))
        .route("/login", get(pages::login_page).post(pages::login))
        .route("/logout", post(pages::logout))
        .route("/lang/{code}", get(pages::set_lang))
        .route("/shopping", get(pages::shopping_lists).post(rest::add_list))
        .route(
            "/shopping/{id}",
            get(pages::shopping_list)
                .patch(rest::update_list)
                .delete(rest::delete_list),
        )
        .route("/shopping/{id}/items", post(rest::add_item))
        .route(
            "/shopping/{id}/items/{item}",
            patch(rest::update_item).delete(rest::delete_item),
        )
        .route("/cards", get(pages::cards).post(rest::add_card))
        .route(
            "/cards/{id}",
            get(pages::card)
                .patch(rest::update_card)
                .delete(rest::delete_card),
        )
        .route("/cards/{id}/charges", post(rest::add_charge))
        .route("/cards/{id}/bills/{month}", patch(rest::pay_card))
        .route(
            "/cards/{id}/charges/{charge}",
            patch(rest::update_charge).delete(rest::delete_charge),
        )
        .route("/balance", get(pages::balance))
        .route("/balance/incomes", post(rest::add_income))
        .route(
            "/balance/incomes/{id}",
            patch(rest::update_income).delete(rest::delete_income),
        )
        .route(
            "/balance/incomes/{id}/months/{month}",
            patch(rest::receive_income),
        )
        .route("/balance/deposits", post(rest::add_deposit))
        .route(
            "/balance/deposits/{id}",
            patch(rest::update_deposit).delete(rest::delete_deposit),
        )
        .route(
            "/transactions",
            get(pages::transactions).post(rest::add_transaction),
        )
        .route(
            "/transactions/{id}",
            patch(rest::update_transaction).delete(rest::delete_transaction),
        )
        .route("/pots", get(pages::pots).post(rest::add_pot))
        .route(
            "/pots/{id}",
            patch(rest::update_pot).delete(rest::delete_pot),
        )
        .route("/pots/{id}/move", post(rest::move_pot))
        .route("/fixed", get(pages::fixed_bills).post(rest::add_fixed))
        .route(
            "/fixed/{id}",
            patch(rest::update_fixed).delete(rest::delete_fixed),
        )
        .route("/fixed/{id}/months/{month}", patch(rest::pay_fixed))
        .route("/wishes", get(pages::wishes).post(rest::add_wish))
        .route(
            "/wishes/{id}",
            patch(rest::update_wish).delete(rest::delete_wish),
        )
        .route("/profile", get(pages::profile).post(pages::save_profile))
        .route("/profile/password", post(pages::change_password))
        .route("/admin", get(admin::page))
        .route("/admin/login", post(admin::login))
        .route("/admin/logout", post(admin::logout))
        .route("/admin/users", post(admin::create_user))
        .route("/admin/whatsapp", get(admin::whatsapp))
        .route(
            "/static/app.css",
            asset(
                "text/css; charset=utf-8",
                include_str!("../../static/app.css"),
            ),
        )
        .route(
            "/static/theme.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../../static/theme.js"),
            ),
        )
        .route(
            "/static/app.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../../static/app.js"),
            ),
        )
        .route(
            "/static/logo.svg",
            asset("image/svg+xml", include_str!("../../static/logo.svg")),
        )
        // Home-screen install: manifest and icons.
        .route(
            "/static/manifest.webmanifest",
            asset(
                "application/manifest+json",
                include_str!("../../static/manifest.webmanifest"),
            ),
        )
        .route(
            "/static/favicon.svg",
            asset("image/svg+xml", include_str!("../../static/favicon.svg")),
        )
        .route(
            "/static/icon-32.png",
            png(include_bytes!("../../static/icon-32.png")),
        )
        .route(
            "/static/icon-192.png",
            png(include_bytes!("../../static/icon-192.png")),
        )
        .route(
            "/static/icon-512.png",
            png(include_bytes!("../../static/icon-512.png")),
        )
        .route(
            "/static/icon-maskable-512.png",
            png(include_bytes!("../../static/icon-maskable-512.png")),
        )
        .route(
            "/static/apple-touch-icon.png",
            png(include_bytes!("../../static/apple-touch-icon.png")),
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
        .layer(middleware::from_fn(session::same_origin))
        .with_state(state)
}

/// A static file compiled into the binary.
fn asset(kind: &'static str, body: &'static str) -> MethodRouter<WebState> {
    get(move || async move { ([(header::CONTENT_TYPE, kind)], body) })
}

/// A PNG compiled into the binary.
fn png(body: &'static [u8]) -> MethodRouter<WebState> {
    get(move || async move { ([(header::CONTENT_TYPE, "image/png")], body) })
}
