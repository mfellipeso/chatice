//! JSON writes from the web UI over the session cookie (called by static/app.js). Each table
//! gets POST {base}, PATCH {base}/{id}, DELETE {base}/{id}; child tables (card charges,
//! shopping items) live under their parent's path, which also fills their parent key, and
//! name their row `{item}`. Field checks are the tools' own, as on /api and MCP.
//! Replies: 201 {data} + Location, 200 {data}, 204; errors are {errors: [..]}: 400 malformed,
//! 401 signed out, 404 unknown id, 422 invalid.

use super::WebState;
use super::pages::Page;
use super::session;
use crate::api::{errors, json_body, reply};
use crate::store::users::User;
use crate::tools;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{MethodRouter, patch, post};
use serde_json::{Map, Value, json};

pub(super) fn signed_in(state: &WebState, headers: &HeaderMap) -> Result<User, Response> {
    session::user(state, headers)
        .map(|(_, u)| u)
        .map_err(|_| errors(StatusCode::UNAUTHORIZED, "sign in first"))
}

/// Fields holding BRL amounts ("12,90" or "1.234,50") and whole numbers ("10" or "10x").
const MONEY: [&str; 4] = ["price", "amount", "credit_limit", "target"];
const INTS: [&str; 4] = ["closing_day", "due_day", "installments", "pay_day"];
/// Fields holding a day: "2026-12-06" or the Brazilian "06/12/2026", stored as the former.
const DATES: [&str; 3] = ["date", "due_date", "target_date"];

/// Form fields as typed: blank strings become null, amounts accept "12,90".
pub(super) fn fields(body: &Bytes) -> Result<Map<String, Value>, Response> {
    let raw: Map<String, Value> = json_body(body)?;
    let mut out = Map::new();
    for (k, v) in raw {
        let v = match v {
            Value::String(s) if s.trim().is_empty() => Value::Null,
            Value::String(s) if MONEY.contains(&k.as_str()) => decimal(&s)
                .parse::<f64>()
                .ok()
                .filter(|p| p.is_finite() && *p >= 0.0)
                .map(|p| json!(p))
                .ok_or_else(|| errors(StatusCode::UNPROCESSABLE_ENTITY, format!("invalid {k}")))?,
            Value::String(s) if INTS.contains(&k.as_str()) => s
                .trim()
                .trim_end_matches(['x', 'X'])
                .trim()
                .parse::<i64>()
                .map(|n| json!(n))
                .map_err(|_| errors(StatusCode::UNPROCESSABLE_ENTITY, format!("invalid {k}")))?,
            Value::String(s) if DATES.contains(&k.as_str()) => date(&s)
                .map(|d| json!(d))
                .ok_or_else(|| errors(StatusCode::UNPROCESSABLE_ENTITY, format!("invalid {k}")))?,
            Value::String(s) => json!(s.trim()),
            v => v,
        };
        out.insert(k, v);
    }
    Ok(out)
}

/// "1.234,50", "1,234.50", "12,90" -> "1234.50", "1234.50", "12.90": the last separator is
/// the decimal one, the others group thousands.
fn decimal(s: &str) -> String {
    let s = s.trim().trim_start_matches("R$").trim();
    // "1.234" is a thousand in Brazil, not one and a bit.
    if s.matches('.').count() == 1 && !s.contains(',') && s.len() - s.rfind('.').unwrap() == 4 {
        return s.replace('.', "");
    }
    match s.rfind([',', '.']) {
        Some(i) => format!("{}.{}", s[..i].replace([',', '.'], ""), &s[i + 1..]),
        None => s.to_string(),
    }
}

/// A valid calendar day as YYYY-MM-DD, from that form or DD/MM/YYYY.
fn date(s: &str) -> Option<String> {
    let s = s.trim();
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%d/%m/%Y"))
        .ok()
        .map(|d| d.format("%Y-%m-%d").to_string())
}

#[test]
fn decimal_accepts_both_locales() {
    assert_eq!(
        decimal("1.234"),
        "1234",
        "a lone dot before three digits groups thousands"
    );
    assert_eq!(decimal("12.5"), "12.5");
    assert_eq!(decimal("12,90"), "12.90");
    assert_eq!(decimal("R$ 1.234,50"), "1234.50");
    assert_eq!(decimal("1,234.50"), "1234.50");
    assert_eq!(decimal("7"), "7");
}

#[test]
fn dates_take_iso_or_brazilian_and_reject_the_rest() {
    assert_eq!(date("2026-12-06").as_deref(), Some("2026-12-06"));
    assert_eq!(date("06/12/2026").as_deref(), Some("2026-12-06"));
    assert_eq!(date("6/1/2026").as_deref(), Some("2026-01-06"));
    assert_eq!(date("2026-13-45"), None);
    assert_eq!(date("31/02/2026"), None);
    assert_eq!(date("soon"), None);
}

/// A checkbox value: true or "true".
fn flag(f: &Map<String, Value>, key: &str) -> bool {
    f.get(key).is_some_and(|v| v == true || v == "true")
}

/// (base path, tool prefix, parent key the path's `{id}` fills; "" for top-level tables).
type Table = (&'static str, &'static str, &'static str);

const TABLES: [Table; 10] = [
    ("/shopping", "shopping_lists", ""),
    ("/shopping/{id}/items", "shopping_items", "list_id"),
    ("/cards", "cards", ""),
    ("/cards/{id}/charges", "card_charges", "card_id"),
    ("/balance/incomes", "income_sources", ""),
    ("/balance/deposits", "deposits", ""),
    ("/transactions", "transactions", ""),
    ("/pots", "pots", ""),
    ("/fixed", "fixed_bills", ""),
    ("/wishes", "wishes", ""),
];

/// Every write route: the tables' create / update / delete, pot moves and month payments.
pub(super) fn routes() -> Router<WebState> {
    let router = Router::new()
        .route("/pots/{id}/move", post(move_pot))
        .route("/cards/{id}/bills/{month}", pay("cards_pay"))
        .route(
            "/balance/incomes/{id}/months/{month}",
            pay("incomes_receive"),
        )
        .route("/fixed/{id}/months/{month}", pay("fixed_bills_pay"));
    TABLES.into_iter().fold(router, |r, table| {
        let (base, _, parent) = table;
        let row = if parent.is_empty() { "id" } else { "item" };
        let op = |op: &'static str| {
            move |State(s): State<WebState>,
                  h: HeaderMap,
                  Path(ids): Path<Vec<i64>>,
                  body: Bytes| async move { write(&s, &h, table, op, &ids, &body) }
        };
        r.route(base, post(op("create"))).route(
            &format!("{base}/{{{row}}}"),
            patch(op("update")).delete(op("delete")),
        )
    })
}

/// `{resource}_{op}`; `ids` are the path's numbers: the parent first, the row last.
fn write(
    state: &WebState,
    headers: &HeaderMap,
    (base, resource, parent): Table,
    op: &str,
    ids: &[i64],
    body: &Bytes,
) -> Page {
    signed_in(state, headers)?;
    let input = match op {
        "create" => {
            let mut f = fields(body)?;
            if !parent.is_empty() {
                f.insert(parent.into(), json!(ids[0]));
            }
            Value::Object(f)
        }
        "delete" => json!({"id": ids.last()}),
        _ => {
            let mut set = fields(body)?;
            // A shopping list always has a day: blanking it keeps the old one.
            if resource == "shopping_lists" && set.get("date").is_some_and(Value::is_null) {
                set.remove("date");
            }
            json!({"id": ids.last(), "set": set})
        }
    };
    let base = base.replace(
        "{id}",
        &ids.first().copied().unwrap_or_default().to_string(),
    );
    Ok(reply(
        op,
        tools::call(&state.db, &format!("{resource}_{op}"), input),
        &format!("{base}/{{id}}"),
    ))
}

/// POST /pots/{id}/move {"amount": "300,00", "out": "true"?}: money into (or out of) a pot.
pub async fn move_pot(
    State(s): State<WebState>,
    h: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Page {
    let user = signed_in(&s, &h)?;
    let f = fields(&body)?;
    let amount = f.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
    let amount = if flag(&f, "out") { -amount } else { amount };
    Ok(
        match tools::call(
            &s.db,
            "pots_move",
            json!({"pot_id": id, "amount": amount, "description": f.get("description")}),
        ) {
            // Taking out more than is saved is not a bad value: say why, in the user's words.
            Err(e) if e.starts_with("only ") => errors(
                StatusCode::CONFLICT,
                crate::i18n::t(&user.locale, "pots.not_enough"),
            ),
            result => reply("update", result, ""),
        },
    )
}

/// PATCH .../{id}/.../{month} {"paid": bool}: marks one month of a card bill, income or
/// fixed bill paid with `tool`.
fn pay(tool: &'static str) -> MethodRouter<WebState> {
    patch(
        move |State(s): State<WebState>,
              h: HeaderMap,
              Path((id, month)): Path<(i64, String)>,
              body: Bytes| async move {
            signed_in(&s, &h)?;
            let paid = flag(&fields(&body)?, "paid");
            Page::Ok(reply(
                "update",
                tools::call(&s.db, tool, json!({"id": id, "month": month, "paid": paid})),
                "",
            ))
        },
    )
}
