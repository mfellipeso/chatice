//! Admin area: a single password from ADMIN_PASSWORD (not a user account), used only to
//! register household users and link WhatsApp. Nobody can sign up on their own.

use super::WebState;
use super::pages::{MIN_PASSWORD, guest_locale};
use super::session;
use super::views::{AdminPage, LoginPage, Tr, Typed, WhatsappPage, render};
use crate::store::sessions::{self, Subject};
use crate::store::users::{self, NewUser};
use crate::whatsapp::link::LinkState;
use crate::{auth, i18n};
use axum::Form;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use qrcode::QrCode;
use qrcode::render::svg;
use serde::Deserialize;
use tracing::{info, warn};

fn login_page(
    state: &WebState,
    headers: &HeaderMap,
    status: StatusCode,
    error: Option<&str>,
) -> Response {
    let tr = Tr::new(&guest_locale(state, headers));
    let error = error.map(|k| tr.t(k));
    render(
        status,
        LoginPage {
            tr,
            nav: "admin-login",
            admin: true,
            error,
            next: String::new(),
            username: String::new(),
        },
    )
}

fn admin_page(
    state: &WebState,
    headers: &HeaderMap,
    status: StatusCode,
    error: Option<&'static str>,
    typed: Typed,
) -> Response {
    let users = state
        .db
        .lock()
        .ok()
        .and_then(|c| users::list(&c).ok())
        .unwrap_or_default();
    let page = AdminPage {
        tr: Tr::new(&guest_locale(state, headers)),
        nav: "admin",
        users,
        error,
        locales: i18n::LOCALES,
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
        admin_page(&state, &headers, StatusCode::OK, None, Typed::default())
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
) -> Response {
    let ok = state
        .admin_hash
        .as_ref()
        .is_some_and(|h| auth::verify_password(&f.password, h));
    if !ok {
        warn!("admin login failed");
        return login_page(
            &state,
            &headers,
            StatusCode::UNAUTHORIZED,
            Some("admin.login_error"),
        );
    }
    let token = match state
        .db
        .lock()
        .map(|c| sessions::create(&c, Subject::Admin, session::ADMIN_TTL_HOURS))
    {
        Ok(Ok(t)) => t,
        _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    info!("admin login");
    let mut res = Redirect::to("/admin").into_response();
    if let Ok(v) = session::set_cookie(&state, &token, session::ADMIN_TTL_HOURS).parse() {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

pub async fn logout(State(state): State<WebState>, headers: HeaderMap) -> Response {
    if let (Some(token), Ok(c)) = (
        session::cookie(&headers, session::cookie_name(&state)),
        state.db.lock(),
    ) {
        let _ = sessions::delete(&c, &token);
    }
    let mut res = Redirect::to("/admin").into_response();
    if let Ok(v) = session::clear_cookie(&state).parse() {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

#[derive(Deserialize)]
pub struct NewUserForm {
    username: String,
    display_name: String,
    phone: String,
    locale: String,
    #[serde(default)]
    pronouns: String,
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
    Form(f): Form<NewUserForm>,
) -> Response {
    if !session::is_admin(&state, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    // After an error the form comes back as typed, without the password.
    let typed = || Typed {
        username: f.username.trim().to_string(),
        display_name: f.display_name.clone(),
        phone: f.phone.clone(),
        locale: f.locale.clone(),
        pronouns: f.pronouns.clone(),
    };
    if f.password != f.confirm {
        return admin_page(
            &state,
            &headers,
            StatusCode::BAD_REQUEST,
            Some("admin.password_mismatch"),
            typed(),
        );
    }
    let username = f.username.trim();
    let valid = valid_username(username)
        && !f.display_name.trim().is_empty()
        && f.password.chars().count() >= MIN_PASSWORD
        && i18n::LOCALES.contains(&f.locale.as_str());
    if !valid {
        return admin_page(
            &state,
            &headers,
            StatusCode::BAD_REQUEST,
            Some("admin.invalid"),
            typed(),
        );
    }
    let hash = auth::hash_password(&f.password);
    let created = state.db.lock().map_err(|e| e.to_string()).and_then(|c| {
        let phone = Some(f.phone.as_str()).filter(|p| !p.trim().is_empty());
        let user = users::create(
            &c,
            NewUser {
                username,
                display_name: f.display_name.trim(),
                phone,
                locale: &f.locale,
            },
        )?;
        users::set_password(&c, user.id, &hash).map_err(|e| e.to_string())?;
        users::set_pronouns(&c, user.id, &f.pronouns)?;
        Ok(user)
    });
    match created {
        Ok(user) => {
            info!(user = %user.username, "user created by admin");
            Redirect::to("/admin").into_response()
        }
        Err(e) => {
            warn!(error = %e, "user creation failed");
            let key = if e.contains("users.username") {
                "admin.username_taken"
            } else if e.contains("phone_key") || e.contains("users.phone") {
                "admin.phone_taken"
            } else if e.starts_with("invalid phone") {
                "admin.bad_phone"
            } else {
                "admin.invalid"
            };
            admin_page(
                &state,
                &headers,
                StatusCode::BAD_REQUEST,
                Some(key),
                typed(),
            )
        }
    }
}

pub async fn whatsapp(State(state): State<WebState>, headers: HeaderMap) -> Response {
    if !session::is_admin(&state, &headers) {
        return Redirect::to("/admin").into_response();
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
