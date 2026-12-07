//! Admin area: a single password from ADMIN_PASSWORD (not a user account), used only to
//! register household users and link WhatsApp. Nobody can sign up on their own.

use super::WebState;
use super::pages::{
    MIN_PASSWORD, Page, end_session, guest_locale, see_other, sign_in, user_error_key,
};
use super::session;
use super::views::{AdminPage, Tr, WhatsappPage, render};
use crate::store::contacts;
use crate::store::sessions::Subject;
use crate::store::users::{self, NewUser};
use crate::whatsapp::link::LinkState;
use crate::{auth, i18n};
use axum::Form;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use qrcode::QrCode;
use qrcode::render::svg;
use serde::Deserialize;
use tracing::{info, warn};

/// The admin sign-in form; `error` is a locale key.
fn login_page(
    state: &WebState,
    headers: &HeaderMap,
    status: StatusCode,
    error: Option<&str>,
) -> Response {
    sign_in(state, headers, status, "admin-login", error, None, "")
}

fn admin_page(
    state: &WebState,
    headers: &HeaderMap,
    status: StatusCode,
    error: Option<&'static str>,
    typed: NewUserForm,
) -> Response {
    let users = state
        .with_db(|c| {
            users::list(c)?
                .into_iter()
                .map(|u| contacts::of(c, u.id).map(|k| (u, k)))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap_or_default();
    let page = AdminPage {
        tr: Tr::new(&guest_locale(state, headers)),
        nav: "admin",
        users,
        error,
        typed,
    };
    render(status, page)
}

pub async fn page(State(state): State<WebState>, headers: HeaderMap) -> Response {
    if state.admin_hash.is_none() {
        return login_page(
            &state,
            &headers,
            StatusCode::SERVICE_UNAVAILABLE,
            Some("admin.disabled"),
        );
    }
    if session::is_admin(&state, &headers) {
        admin_page(
            &state,
            &headers,
            StatusCode::OK,
            None,
            NewUserForm::default(),
        )
    } else {
        login_page(&state, &headers, StatusCode::OK, None)
    }
}

#[derive(Deserialize)]
pub struct AdminLogin {
    password: String,
}

pub async fn login(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(f): Form<AdminLogin>,
) -> Page {
    let ok = state
        .admin_hash
        .as_ref()
        .is_some_and(|h| auth::verify_password(&f.password, h));
    if !ok {
        warn!("admin login failed");
        return Ok(login_page(
            &state,
            &headers,
            StatusCode::UNAUTHORIZED,
            Some("admin.login_error"),
        ));
    }
    let res = session::start(&state, Subject::Admin, session::ADMIN_TTL_HOURS, "/admin")?;
    info!("admin login");
    Ok(res)
}

pub async fn logout(State(state): State<WebState>, headers: HeaderMap) -> Response {
    end_session(&state, &headers, "/admin")
}

/// The new-user form; after an error it comes back as typed. The password fields stay
/// private, so the page cannot echo them.
#[derive(Deserialize, Default)]
pub struct NewUserForm {
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub whatsapp: String,
    #[serde(default)]
    pub telegram: String,
    pub locale: String,
    #[serde(default)]
    pub pronouns: String,
    password: String,
    confirm: String,
}

fn valid_username(u: &str) -> bool {
    !u.is_empty()
        && u.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

pub async fn create_user(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(mut f): Form<NewUserForm>,
) -> Response {
    if !session::is_admin(&state, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    f.username = f.username.trim().to_string();
    let problem = if f.password != f.confirm {
        Some("admin.password_mismatch")
    } else if !valid_username(&f.username)
        || f.password.chars().count() < MIN_PASSWORD
        || !i18n::LOCALES.contains(&f.locale.as_str())
    {
        Some("admin.invalid")
    } else {
        None
    };
    if problem.is_some() {
        return admin_page(&state, &headers, StatusCode::BAD_REQUEST, problem, f);
    }
    let hash = auth::hash_password(&f.password);
    let created = state.db.lock().map_err(|e| e.to_string()).and_then(|c| {
        crate::store::atomic(&c, |c| {
            let user = users::create(
                c,
                NewUser {
                    username: &f.username,
                    display_name: &f.display_name,
                    locale: &f.locale,
                },
            )?;
            users::set_password(c, user.id, &hash).map_err(|e| e.to_string())?;
            users::set_pronouns(c, user.id, &f.pronouns)?;
            super::pages::save_contacts(c, &user, &f.whatsapp, &f.telegram)?;
            Ok(user)
        })
    });
    match created {
        Ok(user) => {
            info!(user = %user.username, "user created by admin");
            see_other("/admin", None)
        }
        Err(e) => {
            warn!(error = %e, "user creation failed");
            let key = user_error_key(&e, "admin.invalid");
            admin_page(&state, &headers, StatusCode::BAD_REQUEST, Some(key), f)
        }
    }
}

/// DELETE /admin/users/{id}: removes the user and everything private to them.
pub async fn delete_user(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if !session::is_admin(&state, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let deleted = state.db.lock().map_err(|e| e.to_string()).and_then(|c| {
        crate::store::atomic(&c, |c| users::delete(c, id).map_err(|e| e.to_string()))
    });
    match deleted {
        Ok(true) => {
            info!(user = id, "user deleted by admin");
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            warn!(user = id, error = %e, "user deletion failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub async fn whatsapp(State(state): State<WebState>, headers: HeaderMap) -> Response {
    if !session::is_admin(&state, &headers) {
        return see_other("/admin", None);
    }
    let (status, qr_svg, pair_code) = match state.link.get() {
        LinkState::Starting => ("wa.starting", None, None),
        LinkState::Qr(payload) => {
            let svg = QrCode::new(payload.as_bytes()).ok().map(|code| {
                code.render::<svg::Color>()
                    .min_dimensions(256, 256)
                    .dark_color(svg::Color("#000000"))
                    .light_color(svg::Color("#ffffff"))
                    .build()
            });
            ("wa.scan", svg, None)
        }
        LinkState::PairCode(code) => ("wa.pair_code", None, Some(code)),
        LinkState::Connected => ("wa.connected", None, None),
        LinkState::LoggedOut => ("wa.logged_out", None, None),
    };
    let refresh = status != "wa.connected";
    let page = WhatsappPage {
        tr: Tr::new(&guest_locale(&state, &headers)),
        nav: "admin",
        status,
        qr_svg,
        pair_code,
        refresh,
    };
    render(StatusCode::OK, page)
}
