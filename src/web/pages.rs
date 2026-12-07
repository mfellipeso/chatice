//! Household user pages: login, home (open shopping lists + month report), shopping lists, profile.

use super::WebState;
use super::session;
use super::views::Nav;
use super::views::{
    Balance, BalancePage, Card, CardPage, CardsPage, Chip, FixedBill, FixedPage, HomePage,
    LoginPage, Overview, Pot, PotsPage, ProfilePage, Report, ShoppingList, ShoppingListPage,
    ShoppingListsPage, Tr, TransactionsPage, Txn, Wish, WishesPage, render,
};
use crate::chat::Outgoing;
use crate::store::sessions::{self, Subject};
use crate::store::{self, contacts, conversation, users};
use crate::{auth, i18n, tools};
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

pub const MIN_PASSWORD: usize = 8;

/// A page or JSON reply, or the redirect / error reply that replaced it.
pub(super) type Page<T = Response> = Result<T, Response>;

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

/// The sign-in form (user or admin); `error` is a locale key, `username` what was typed.
pub(super) fn sign_in(
    state: &WebState,
    headers: &HeaderMap,
    status: StatusCode,
    nav: Nav,
    error: Option<&str>,
    next: Option<String>,
    username: &str,
) -> Response {
    let tr = Tr::new(&guest_locale(state, headers));
    let error = error.map(|k| tr.t(k));
    let page = LoginPage {
        tr,
        nav,
        error,
        next: local_path(next).unwrap_or_default(),
        username: username.trim().to_string(),
    };
    render(status, page)
}

pub async fn login_page(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(q): Query<Next>,
) -> Response {
    sign_in(&state, &headers, StatusCode::OK, "", None, q.next, "")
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
) -> Page {
    let user = check_password(&state, &f.username.trim().to_lowercase(), &f.password);
    let Some(user) = user else {
        warn!(username = %f.username, "login failed");
        return Ok(sign_in(
            &state,
            &headers,
            StatusCode::UNAUTHORIZED,
            "",
            Some("login.error"),
            f.next,
            &f.username,
        ));
    };
    let to = local_path(f.next).unwrap_or("/".into());
    let res = session::start(&state, Subject::User(user.id), session::USER_TTL_HOURS, &to)?;
    info!(user = %user.username, "login");
    Ok(res)
}

/// The user with this password; an unknown name still costs a hash check, so timing does
/// not tell which names exist.
fn check_password(state: &WebState, username: &str, password: &str) -> Option<users::User> {
    match state
        .with_db(|c| users::credentials(c, username))
        .ok()
        .flatten()
    {
        Some((user, hash)) => auth::verify_password(password, &hash).then_some(user),
        None => {
            auth::verify_dummy(password);
            None
        }
    }
}

pub async fn logout(State(state): State<WebState>, headers: HeaderMap) -> Response {
    end_session(&state, &headers, "/login")
}

/// Deletes the current session (user or admin) and clears its cookie.
pub(super) fn end_session(state: &WebState, headers: &HeaderMap, to: &str) -> Response {
    if let Some(token) = session::cookie(headers, session::cookie_name(state)) {
        let _ = state.with_db(|c| sessions::delete(c, &token));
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
    if let Ok((_, user)) = session::user(&state, &headers) {
        let saved = state.with_db(|c| users::update_profile(c, user.id, &user.display_name, &code));
        match saved {
            Ok(_) => info!(user = %user.username, locale = %code, "language changed"),
            Err(_) => warn!(user = %user.username, "language change failed"),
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

/// A tool reply read as `T`; a reply that does not fit is a 500.
fn call_as<T: serde::de::DeserializeOwned>(state: &WebState, name: &str, args: Value) -> Page<T> {
    serde_json::from_value(call(state, name, args)?)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The row `id` of a list tool, or 404.
fn one<T: serde::de::DeserializeOwned>(state: &WebState, tool: &str, id: i64) -> Page<T> {
    rows(&call(state, tool, json!({"id": id}))?)
        .pop()
        .ok_or_else(|| StatusCode::NOT_FOUND.into_response())
}

/// The rows of a list reply; a row that does not fit the view is skipped and logged, so one
/// odd record never empties the whole table.
pub(super) fn rows<T: serde::de::DeserializeOwned>(v: &Value) -> Vec<T> {
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            T::deserialize(r)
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
    (store::month_shift(month, -1), store::month_shift(month, 1))
}

pub async fn home(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(q): Query<Filter>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let month = month_or_now(&q.month);
    let lists = call(
        &state,
        "shopping_lists_list",
        json!({"done": false, "per_page": 100}),
    )?;
    let report: Report = call_as(&state, "report", json!({"month": &month}))?;
    let ov: Overview = call_as(&state, "overview", json!({"month": &month}))?;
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
fn month_or_now(m: &str) -> String {
    match pick_month(m) {
        m if !m.is_empty() => m,
        _ => conversation::today()[..7].to_string(),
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
    let list: ShoppingList = one(&state, "shopping_lists_list", id)?;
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
    let (_, q) = clean(&s, &[]);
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
    let card: Card = one(&state, "cards_list", id)?;
    let (_, q) = clean(&s, &[]);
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
    let month = month_or_now(&s.month);
    let balance: Balance = call_as(&state, "balance", json!({"month": &month}))?;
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
    state
        .with_db(users::list)
        .map(|us| us.into_iter().map(|u| u.display_name).collect())
        .unwrap_or_default()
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
    let today = conversation::today();
    let month = month_or_now(&f.month);
    let (kind, q) = clean(&f, &TYPE_FILTERS);
    // ponytail: first 100 entries of the month; paginate when a month gets that busy.
    // Paid bills sink to the bottom, as on every checklist.
    let args = json!({"per_page": 100, "month": &month, "sort": "done,-date",
        "type": non_empty(&kind), "search": non_empty(&q)});
    let rows: Vec<Txn> = rows(&call(&state, "transactions_list", args)?);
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
            chips: chips("status", &TYPE_FILTERS, &kind, &q, &month),
            rows,
            today,
            filter: kind,
            q,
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
    let month = month_or_now(&s.month);
    let fixed: Vec<FixedBill> = rows(&call(
        &state,
        "fixed_bills_list",
        json!({"per_page": 100, "month": &month}),
    )?);
    let sum = |paid: bool| {
        fixed
            .iter()
            .filter(|f| f.paid == paid)
            .map(|f| f.paid_amount.filter(|_| paid).unwrap_or(f.amount))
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
    state: &WebState,
    user: users::User,
    notice: Option<&'static str>,
    error: Option<&'static str>,
) -> ProfilePage {
    ProfilePage {
        tr: Tr::new(&user.locale),
        nav: "user",
        contacts: state
            .with_db(|c| contacts::of(c, user.id))
            .unwrap_or_default(),
        user,
        notice,
        error,
    }
}

/// Saves both chat phones; a changed phone must be verified again (see `verify_contact`).
pub(super) fn save_contacts(
    c: &Connection,
    user: &users::User,
    whatsapp: &str,
    telegram: &str,
) -> Result<(), String> {
    contacts::set(c, user.id, contacts::TELEGRAM, telegram)?;
    contacts::set(c, user.id, contacts::WHATSAPP, whatsapp)?;
    Ok(())
}

/// Issues the code for the user's `channel` phone, addressed for that channel's bot: the phone
/// on WhatsApp, the account that shared the phone on Telegram. None during the cooldown.
fn code_for(c: &Connection, user: &users::User, channel: &str) -> Result<Option<Outgoing>, String> {
    let saved = contacts::of(c, user.id).map_err(|e| e.to_string())?;
    let Some(contact) = saved.get(channel).cloned() else {
        return Err("invalid phone: blank".into());
    };
    let to = match channel {
        contacts::WHATSAPP => contact.phone,
        _ => contacts::telegram_chat(c, user.id)
            .map_err(|e| e.to_string())?
            .ok_or("telegram phone not shared")?,
    };
    let text = crate::chat::issue_code(c, user, channel).map_err(|e| e.to_string())?;
    Ok(text.map(|text| Outgoing { to, text }))
}

#[derive(Deserialize)]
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
        "confirmed" => Some("profile.confirmed"),
        "code_sent" => Some("profile.code_sent"),
        "code_wait" => Some("profile.code_wait"),
        "channel_off" => Some("profile.channel_off"),
        "telegram_share" => Some("profile.telegram_share"),
        _ => None,
    };
    let (_, user) = session::user(&state, &headers)?;
    Ok(render(
        StatusCode::OK,
        profile_page(&state, user, notice, None),
    ))
}

#[derive(Deserialize)]
pub struct ProfileForm {
    display_name: String,
    #[serde(default)]
    whatsapp: String,
    #[serde(default)]
    telegram: String,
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
    let saved = state.with_db(|c| {
        Ok::<_, ()>(store::atomic(c, |c| {
            let u = users::update_profile(c, user.id, &f.display_name, &f.locale)?;
            users::set_pronouns(c, u.id, &f.pronouns)?;
            save_contacts(c, &u, &f.whatsapp, &f.telegram)?;
            Ok(u)
        }))
    })?;
    Ok(match saved {
        Ok(u) => {
            info!(user = %u.username, "profile updated");
            see_other("/profile?saved=profile", None)
        }
        Err(e) => {
            warn!(user = %user.username, error = %e, "profile update failed");
            let key = user_error_key(&e, "profile.error");
            render(
                StatusCode::BAD_REQUEST,
                profile_page(&state, user, None, Some(key)),
            )
        }
    })
}

#[derive(Deserialize)]
pub struct CodeForm {
    channel: String,
    #[serde(default)]
    code: String,
}

pub async fn confirm_contact(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(f): Form<CodeForm>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    if state.with_db(|c| contacts::confirm(c, user.id, &f.channel, &f.code))? {
        info!(user = %user.username, channel = %f.channel, "phone confirmed");
        return Ok(see_other("/profile?saved=confirmed", None));
    }
    warn!(user = %user.username, channel = %f.channel, "phone confirmation failed");
    let page = profile_page(&state, user, None, Some("profile.bad_code"));
    Ok(render(StatusCode::BAD_REQUEST, page))
}

#[derive(Deserialize)]
pub struct VerifyForm {
    channel: String,
    #[serde(default)]
    whatsapp: String,
    #[serde(default)]
    telegram: String,
}

/// The Verify button next to a phone: saves that phone and sends it a confirmation code.
pub async fn verify_contact(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(f): Form<VerifyForm>,
) -> Page {
    let (_, user) = session::user(&state, &headers)?;
    let (phone, outbox) = match f.channel.as_str() {
        contacts::WHATSAPP => (&f.whatsapp, &state.whatsapp_out),
        contacts::TELEGRAM => (&f.telegram, &state.telegram_out),
        _ => return Err(StatusCode::BAD_REQUEST.into_response()),
    };
    // The phone is kept even when no code can go out yet (Telegram not shared).
    let saved = state.with_db(|c| Ok::<_, ()>(contacts::set(c, user.id, &f.channel, phone)))?;
    let code = match saved {
        Ok(_) => {
            state.with_db(|c| Ok::<_, ()>(store::atomic(c, |c| code_for(c, &user, &f.channel))))?
        }
        Err(e) => Err(e),
    };
    let notice = match code {
        Ok(Some(m)) => match outbox.send(m) {
            Ok(()) => "code_sent",
            Err(_) => "channel_off",
        },
        Ok(None) => "code_wait",
        Err(e) if e.contains("not shared") => "telegram_share",
        Err(e) => {
            warn!(user = %user.username, error = %e, "phone verification failed");
            let key = user_error_key(&e, "profile.error");
            return Ok(render(
                StatusCode::BAD_REQUEST,
                profile_page(&state, user, None, Some(key)),
            ));
        }
    };
    Ok(see_other(&format!("/profile?saved={notice}"), None))
}

/// Locale key for a users store error; `fallback` for any other.
pub(super) fn user_error_key(e: &str, fallback: &'static str) -> &'static str {
    if e.contains("users.username") {
        "admin.username_taken"
    } else if e.starts_with("invalid phone") {
        "admin.bad_phone"
    } else if e.contains("name is required") {
        "profile.name_required"
    } else {
        fallback
    }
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
            profile_page(&state, user, None, Some("profile.password_mismatch")),
        ));
    }
    let current_ok = check_password(&state, &user.username, &f.current).is_some();
    let problem = if !current_ok {
        Some((StatusCode::UNAUTHORIZED, "profile.password_wrong"))
    } else if f.new.chars().count() < MIN_PASSWORD {
        Some((StatusCode::UNPROCESSABLE_ENTITY, "profile.password_short"))
    } else {
        None
    };
    if let Some((status, key)) = problem {
        warn!(user = %user.username, reason = key, "password change rejected");
        return Ok(render(status, profile_page(&state, user, None, Some(key))));
    }
    let hash = auth::hash_password(&f.new);
    state.with_db(|c| {
        users::set_password(c, user.id, &hash)?;
        sessions::delete_others(c, user.id, &token)
    })?;
    info!(user = %user.username, "password changed");
    Ok(see_other("/profile?saved=password", None))
}
