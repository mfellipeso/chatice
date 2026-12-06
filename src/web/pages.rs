//! Household user pages: login, home (open shopping lists + month report), shopping lists, profile.

use super::WebState;
use super::session;
use super::views::{
    Balance, BalancePage, Card, CardPage, CardsPage, Chip, FixedBill, FixedPage, HomePage,
    LoginPage, Overview, Pot, PotsPage, ProfilePage, Report, ShoppingList, ShoppingListPage,
    ShoppingListsPage, Tr, TransactionsPage, Txn, Wish, WishesPage, render,
};
use crate::store::sessions::{self, Subject};
use crate::store::{self, conversation, users};
use crate::{auth, i18n, tools};
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

pub const MIN_PASSWORD: usize = 8;

/// A page, or the redirect / error reply that replaced it.
type Page = Result<Response, Response>;

/// Locale for signed-out pages: `lang` cookie, then Accept-Language, then the app default.
pub fn guest_locale(state: &WebState, headers: &HeaderMap) -> String {
    let accept = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok());
    i18n::negotiate(
        session::cookie(headers, "lang").as_deref(),
        accept,
        &state.default_locale,
    )
}

pub(super) fn see_other(to: &str, cookie: Option<String>) -> Response {
    let mut res = Redirect::to(to).into_response();
    if let Some(c) = cookie.and_then(|c| c.parse().ok()) {
        res.headers_mut().insert(header::SET_COOKIE, c);
    }
    res
}

/// Only local paths: never redirect to another site.
pub fn local_path(p: Option<String>) -> Option<String> {
    p.filter(|b| b.starts_with('/') && !b.starts_with("//") && !b.contains('\\'))
}

#[derive(Deserialize)]
pub struct Next {
    next: Option<String>,
}

pub async fn login_page(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(q): Query<Next>,
) -> Response {
    let page = LoginPage {
        tr: Tr::new(&guest_locale(&state, &headers)),
        nav: "",
        error: None,
        next: local_path(q.next).unwrap_or_default(),
        username: String::new(),
    };
    render(StatusCode::OK, page)
}

#[derive(Deserialize)]
pub struct LoginForm {
    username: String,
    password: String,
    next: Option<String>,
}

pub async fn login(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(f): Form<LoginForm>,
) -> Response {
    let found = state.db.lock().ok().and_then(|c| {
        users::credentials(&c, &f.username.trim().to_lowercase())
            .ok()
            .flatten()
    });
    let user = match found {
        Some((user, hash)) => auth::verify_password(&f.password, &hash).then_some(user),
        None => {
            auth::verify_dummy(&f.password);
            None
        }
    };
    let Some(user) = user else {
        warn!(username = %f.username, "login failed");
        let tr = Tr::new(&guest_locale(&state, &headers));
        let error = Some(tr.t("login.error"));
        return render(
            StatusCode::UNAUTHORIZED,
            LoginPage {
                tr,
                nav: "",
                error,
                next: local_path(f.next).unwrap_or_default(),
                username: f.username.trim().to_string(),
            },
        );
    };
    let token = match state.db.lock() {
        Ok(c) => sessions::create(&c, Subject::User(user.id), session::USER_TTL_HOURS),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    match token {
        Ok(token) => {
            info!(user = %user.username, "login");
            see_other(
                &local_path(f.next).unwrap_or("/".into()),
                Some(session::set_cookie(&state, &token, session::USER_TTL_HOURS)),
            )
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub async fn logout(State(state): State<WebState>, headers: HeaderMap) -> Response {
    end_session(&state, &headers, "/login")
}

/// Deletes the current session (user or admin) and clears its cookie.
pub(super) fn end_session(state: &WebState, headers: &HeaderMap, to: &str) -> Response {
    if let (Some(token), Ok(c)) = (
        session::cookie(headers, session::cookie_name(state)),
        state.db.lock(),
    ) {
        let _ = sessions::delete(&c, &token);
    }
    see_other(to, Some(session::clear_cookie(state)))
}

#[derive(Deserialize)]
pub struct Back {
    back: Option<String>,
}

/// Path of a Referer header; only the path is kept, so it can never leave this site.
fn referer_path(headers: &HeaderMap) -> Option<String> {
    let r = headers.get(header::REFERER)?.to_str().ok()?;
    let rest = r.split_once("://")?.1;
    Some(rest[rest.find('/')?..].to_string())
}

/// Switches the language: saved on the signed-in user's profile, and in a cookie for guests.
pub async fn set_lang(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Query(q): Query<Back>,
) -> Response {
    let back = local_path(q.back)
        .or_else(|| local_path(referer_path(&headers)))
        .unwrap_or("/".into());
    if !i18n::LOCALES.contains(&code.as_str()) {
        return see_other(&back, None);
    }
    if let (Ok((_, user)), Ok(c)) = (session::user(&state, &headers), state.db.lock()) {
        match users::update_profile(
            &c,
            user.id,
            &user.display_name,
            user.phone.as_deref(),
            &code,
        ) {
            Ok(_) => info!(user = %user.username, locale = %code, "language changed"),
            Err(e) => warn!(user = %user.username, error = %e, "language change failed"),
        }
    }
    see_other(
        &back,
        Some(format!(
            "lang={code}; Path=/; Max-Age=31536000; SameSite=Lax"
        )),
    )
}

pub(super) fn call(state: &WebState, name: &str, args: Value) -> Result<Value, Response> {
    tools::call(&state.db, name, args)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The rows of a list reply; a row that does not fit the view is skipped and logged, so one
/// odd record never empties the whole table.
pub(super) fn rows<T: serde::de::DeserializeOwned>(v: &Value) -> Vec<T> {
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            serde_json::from_value(r.clone())
                .map_err(|e| warn!(error = %e, id = %r["id"], "row skipped"))
                .ok()
        })
        .collect()
}

/// `?status=…&q=…&month=…` on the list pages; unknown statuses mean "all". On the ledger,
/// status is the entry type, under the name the shared month and search controls keep.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    status: String,
    q: String,
    month: String,
}

/// The month before and after "YYYY-MM".
fn around(month: &str) -> (String, String) {
    let y: i32 = month[..4].parse().unwrap_or(2000);
    let m: i32 = month[5..].parse().unwrap_or(1);
    let i = y * 12 + m - 1;
    let name = |i: i32| format!("{:04}-{:02}", i / 12, i % 12 + 1);
    (name(i - 1), name(i + 1))
}

pub async fn home(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(q): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let month = month_or_now(&state, &q.month)?;
    let lists = call(
        &state,
        "shopping_lists_list",
        json!({"done": false, "per_page": 100}),
    )?;
    let report = call(&state, "report", json!({"month": &month}))?;
    let ov = call(&state, "overview", json!({"month": &month}))?;
    let (Ok(report), Ok(ov)) = (
        serde_json::from_value::<Report>(report),
        serde_json::from_value::<Overview>(ov),
    ) else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR.into_response());
    };
    let lists: Vec<ShoppingList> = rows(&lists);
    let tr = Tr::new(&user.locale);
    let (prev, next) = around(&month);
    let page = HomePage {
        tr,
        nav: "user",
        missing: lists.iter().map(|l| l.items - l.bought).sum(),
        lists,
        report,
        ov,
        prev,
        next,
    };
    Ok(render(StatusCode::OK, page))
}

/// The `?month=YYYY-MM` filter, or "" when absent or malformed.
fn pick_month(m: &str) -> String {
    store::valid_month(m.trim())
        .map(str::to_string)
        .unwrap_or_default()
}

/// None for a blank filter: "all months", "any status", no search.
fn non_empty(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

/// The picked month, else the current one.
fn month_or_now(state: &WebState, m: &str) -> Result<String, Response> {
    match pick_month(m) {
        m if !m.is_empty() => Ok(m),
        _ => today(state).map(|d| d[..7].to_string()),
    }
}

/// Filter links that keep the search text.
fn chips(
    key: &str,
    options: &[(&str, &'static str)],
    status: &str,
    q: &str,
    month: &str,
) -> Vec<Chip> {
    options
        .iter()
        .map(|&(value, label)| {
            let mut params = vec![];
            if !value.is_empty() {
                params.push((key, value));
            }
            if !q.is_empty() {
                params.push(("q", q));
            }
            if !month.is_empty() {
                params.push(("month", month));
            }
            let query = serde_urlencoded::to_string(params).unwrap_or_default();
            Chip {
                href: if query.is_empty() {
                    "?".into()
                } else {
                    format!("?{query}")
                },
                label,
                active: value == status,
            }
        })
        .collect()
}

const LIST_FILTERS: [(&str, &str); 3] = [
    ("", "shopping.filter_all"),
    ("open", "shopping.open"),
    ("done", "shopping.done"),
];
// Unchecked items of a finished list count as ignored; there is no separate filter for them.
const ITEM_FILTERS: [(&str, &str); 3] = [
    ("", "shopping.filter_all"),
    ("pending", "shopping.pending"),
    ("bought", "shopping.bought"),
];

/// Normalises a filter: unknown statuses become "all", search text is trimmed.
fn clean(f: &Filter, allowed: &[(&str, &str)]) -> (String, String) {
    let status = if allowed.iter().any(|(v, _)| *v == f.status) {
        f.status.clone()
    } else {
        String::new()
    };
    (status, f.q.trim().to_string())
}

pub async fn shopping_lists(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let (status, q) = clean(&f, &LIST_FILTERS);
    let done = match status.as_str() {
        "open" => Some(false),
        "done" => Some(true),
        _ => None,
    };
    // ponytail: first 100 lists only; paginate when a household outgrows that.
    let month = pick_month(&f.month);
    let args =
        json!({"per_page": 100, "done": done, "search": non_empty(&q), "month": non_empty(&month)});
    let v = call(&state, "shopping_lists_list", args)?;
    Ok(render(
        StatusCode::OK,
        ShoppingListsPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            lists: rows(&v),
            chips: chips("status", &LIST_FILTERS, &status, &q, &month),
            status,
            q,
            month,
        },
    ))
}

pub async fn shopping_list(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(f): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let list = rows::<ShoppingList>(&call(&state, "shopping_lists_list", json!({"id": id}))?)
        .pop()
        .ok_or_else(|| StatusCode::NOT_FOUND.into_response())?;
    let (status, q) = clean(&f, &ITEM_FILTERS);
    let args = json!({
        "list_id": id,
        "per_page": 100,
        "status": non_empty(&status),
        "search": non_empty(&q),
    });
    let v = call(&state, "shopping_items_list", args)?;
    Ok(render(
        StatusCode::OK,
        ShoppingListPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            list,
            items: rows(&v),
            chips: chips("status", &ITEM_FILTERS, &status, &q, ""),
            status,
            q,
        },
    ))
}

pub async fn cards(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(s): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let q = s.q.trim().to_string();
    let v = call(
        &state,
        "cards_list",
        json!({"per_page": 100, "search": non_empty(&q)}),
    )?;
    Ok(render(
        StatusCode::OK,
        CardsPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            cards: rows(&v),
            q,
        },
    ))
}

pub async fn card(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(s): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let card = rows::<Card>(&call(&state, "cards_list", json!({"id": id}))?)
        .pop()
        .ok_or_else(|| StatusCode::NOT_FOUND.into_response())?;
    let q = s.q.trim().to_string();
    // ponytail: newest 100 charges; paginate with the statement view.
    let month = pick_month(&s.month);
    let args = json!({"card_id": id, "per_page": 100, "search": non_empty(&q), "month": non_empty(&month)});
    let v = call(&state, "card_charges_list", args)?;
    Ok(render(
        StatusCode::OK,
        CardPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            card,
            charges: rows(&v),
            q,
            month,
        },
    ))
}

pub async fn balance(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(s): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let month = month_or_now(&state, &s.month)?;
    let b = call(
        &state,
        "balance",
        json!({"month": non_empty(&pick_month(&s.month))}),
    )?;
    let incomes = call(
        &state,
        "income_sources_list",
        json!({"per_page": 100, "month": &month}),
    )?;
    // ponytail: newest 100 deposits; paginate with the statement view.
    let deposits = call(
        &state,
        "deposits_list",
        json!({"per_page": 100, "month": &month}),
    )?;
    let balance = serde_json::from_value::<Balance>(b)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    Ok(render(
        StatusCode::OK,
        BalancePage {
            tr: Tr::new(&user.locale),
            nav: "user",
            balance,
            incomes: rows(&incomes),
            deposits: rows(&deposits),
            month,
            people: household(&state),
            me: user.display_name.clone(),
        },
    ))
}

/// Display names of every user, the names `person` fields hold.
fn household(state: &WebState) -> Vec<String> {
    let c = state.db.lock().unwrap_or_else(|e| e.into_inner());
    crate::store::users::list(&c)
        .map(|us| us.into_iter().map(|u| u.display_name).collect())
        .unwrap_or_default()
}

fn today(state: &WebState) -> Result<String, Response> {
    match state.db.lock().map(|c| conversation::today(&c)) {
        Ok(Ok(d)) => Ok(d),
        _ => Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
    }
}

const TYPE_FILTERS: [(&str, &str); 8] = [
    ("", "type.all"),
    ("one_off", "type.one_off"),
    ("bill", "type.bill"),
    ("fixed", "type.fixed"),
    ("installments", "type.installments"),
    ("card", "type.card"),
    ("income", "type.income"),
    ("saving", "type.saving"),
];

pub async fn transactions(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let today = today(&state)?;
    let month = month_or_now(&state, &f.month)?;
    let kind = TYPE_FILTERS
        .iter()
        .find(|t| !t.0.is_empty() && t.0 == f.status)
        .map_or("", |t| t.0);
    // ponytail: first 100 entries of the month; paginate when a month gets that busy.
    // Paid bills sink to the bottom, as on every checklist.
    let mut q = json!({"per_page": 100, "month": &month, "sort": "done,-date"});
    if !kind.is_empty() {
        q["type"] = json!(kind);
    }
    if !f.q.is_empty() {
        q["search"] = json!(f.q);
    }
    let rows: Vec<Txn> = rows(&call(&state, "transactions_list", q)?);
    let sum = |incoming: bool| {
        // Piggy bank moves stay in the household, so they are neither in nor out.
        rows.iter()
            .filter(|t| t.kind != "saving" && t.incoming() == incoming)
            .map(|t| t.amount.abs())
            .sum()
    };
    Ok(render(
        StatusCode::OK,
        TransactionsPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            money_in: sum(true),
            money_out: sum(false),
            chips: chips("status", &TYPE_FILTERS, kind, &f.q, &month),
            rows,
            today,
            filter: kind.to_string(),
            q: f.q,
            month,
        },
    ))
}

pub async fn pots(State(state): State<WebState>, headers: HeaderMap) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let pots: Vec<Pot> = rows(&call(&state, "pots_list", json!({"per_page": 100}))?);
    let moves = call(
        &state,
        "transactions_list",
        json!({"type": "saving", "per_page": 50, "sort": "-date,-id"}),
    )?;
    Ok(render(
        StatusCode::OK,
        PotsPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            total: pots.iter().map(|p| p.balance).sum(),
            pots,
            moves: rows(&moves),
        },
    ))
}

pub async fn fixed_bills(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(s): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let month = month_or_now(&state, &s.month)?;
    let fixed: Vec<FixedBill> = rows(&call(
        &state,
        "fixed_bills_list",
        json!({"per_page": 100, "month": &month}),
    )?);
    let sum = |paid: bool| {
        fixed
            .iter()
            .filter(|f| f.paid == paid)
            .map(|f| {
                if paid {
                    f.paid_amount.unwrap_or(f.amount)
                } else {
                    f.amount
                }
            })
            .sum()
    };
    Ok(render(
        StatusCode::OK,
        FixedPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            unpaid: sum(false),
            paid: sum(true),
            fixed,
            month,
        },
    ))
}

pub async fn wishes(State(state): State<WebState>, headers: HeaderMap) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let wishes: Vec<Wish> = rows(&call(&state, "wishes_list", json!({"per_page": 100}))?);
    let total = wishes
        .iter()
        .filter(|w| !w.bought)
        .filter_map(|w| w.price)
        .sum();
    Ok(render(
        StatusCode::OK,
        WishesPage {
            tr: Tr::new(&user.locale),
            nav: "user",
            wishes,
            total,
        },
    ))
}

fn profile_page(
    user: users::User,
    notice: Option<&'static str>,
    error: Option<&'static str>,
) -> ProfilePage {
    ProfilePage {
        tr: Tr::new(&user.locale),
        nav: "user",
        user,
        notice,
        error,
        locales: i18n::LOCALES,
    }
}

#[derive(Deserialize, Default)]
pub struct Saved {
    #[serde(default)]
    saved: String,
}

pub async fn profile(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(q): Query<Saved>,
) -> Page {
    let notice = match q.saved.as_str() {
        "profile" => Some("profile.saved"),
        "password" => Some("profile.password_saved"),
        _ => None,
    };
    let (_, user) = session::user(&state, &headers)?;
    Ok(render(StatusCode::OK, profile_page(user, notice, None)))
}

#[derive(Deserialize)]
pub struct ProfileForm {
    display_name: String,
    phone: String,
    locale: String,
    #[serde(default)]
    pronouns: String,
}

pub async fn save_profile(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(f): Form<ProfileForm>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let saved = match state.db.lock() {
        Ok(c) => users::update_profile(&c, user.id, &f.display_name, Some(&f.phone), &f.locale)
            .and_then(|u| users::set_pronouns(&c, u.id, &f.pronouns).map(|_| u)),
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
    };
    Ok(match saved {
        Ok(u) => {
            info!(user = %u.username, "profile updated");
            see_other("/profile?saved=profile", None)
        }
        Err(e) => {
            warn!(user = %user.username, error = %e, "profile update failed");
            let key = if e.contains("name is required") {
                "profile.name_required"
            } else if e.starts_with("invalid phone") {
                "admin.bad_phone"
            } else {
                "profile.error"
            };
            render(StatusCode::BAD_REQUEST, profile_page(user, None, Some(key)))
        }
    })
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current: String,
    new: String,
    confirm: String,
}

pub async fn change_password(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(f): Form<PasswordForm>,
) -> Page {
    let (token, user) = session::user(&state, &headers)?;
    if f.new != f.confirm {
        warn!(user = %user.username, "password change rejected");
        return Ok(render(
            StatusCode::UNPROCESSABLE_ENTITY,
            profile_page(user, None, Some("profile.password_mismatch")),
        ));
    }
    let current_ok = state
        .db
        .lock()
        .ok()
        .and_then(|c| users::credentials(&c, &user.username).ok().flatten())
        .is_some_and(|(_, hash)| auth::verify_password(&f.current, &hash));
    let problem = if !current_ok {
        Some((StatusCode::UNAUTHORIZED, "profile.password_wrong"))
    } else if f.new.chars().count() < MIN_PASSWORD {
        Some((StatusCode::UNPROCESSABLE_ENTITY, "profile.password_short"))
    } else {
        None
    };
    if let Some((status, key)) = problem {
        warn!(user = %user.username, reason = key, "password change rejected");
        return Ok(render(status, profile_page(user, None, Some(key))));
    }
    let hash = auth::hash_password(&f.new);
    match state.db.lock().map(|c| {
        users::set_password(&c, user.id, &hash)
            .and_then(|_| sessions::delete_others(&c, user.id, &token))
    }) {
        Ok(Ok(())) => {
            info!(user = %user.username, "password changed");
            Ok(see_other("/profile?saved=password", None))
        }
        _ => Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
    }
}
