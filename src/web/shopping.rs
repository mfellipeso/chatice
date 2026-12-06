//! Shopping writes from the web UI, as JSON over the session cookie (called by static/app.js).
//!
//! | Route                                   | Reply                          |
//! |-----------------------------------------|--------------------------------|
//! | POST   /shopping                        | 201 {data} + Location          |
//! | PATCH  /shopping/{id}                   | 200 {data}  (name, date, done) |
//! | DELETE /shopping/{id}                   | 204                            |
//! | POST   /shopping/{id}/items             | 201 {data}                     |
//! | PATCH  /shopping/{id}/items/{item}      | 200 {data}  (item, qty, price, status) |
//! | DELETE /shopping/{id}/items/{item}      | 204                            |
//!
//! Errors are {errors: [..]}: 400 malformed, 401 signed out, 404 unknown id, 422 invalid.

use super::WebState;
use super::session;
use crate::api::{errors, json_body, tool_error};
use crate::tools;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

pub(super) fn signed_in(state: &WebState, headers: &HeaderMap) -> Result<(), Response> {
    session::user(state, headers)
        .map(|_| ())
        .map_err(|_| errors(StatusCode::UNAUTHORIZED, "sign in first"))
}

/// Fields holding BRL amounts ("12,90" or "1.234,50") and whole numbers ("10" or "10x").
const MONEY: [&str; 4] = ["price", "amount", "credit_limit", "target"];
const INTS: [&str; 4] = ["closing_day", "due_day", "installments", "pay_day"];
/// Fields holding a day: "2026-12-06" or the Brazilian "06/12/2026", stored as the former.
const DATES: [&str; 3] = ["date", "due_date", "target_date"];

/// Keeps only the allowed fields; blank strings become null, amounts accept "12,90".
pub(super) fn fields(body: &Bytes, allowed: &[&str]) -> Result<Map<String, Value>, Response> {
    let raw: Map<String, Value> = json_body(body)?;
    let mut out = Map::new();
    for (k, v) in raw {
        if !allowed.contains(&k.as_str()) {
            return Err(errors(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("unknown field: {k}"),
            ));
        }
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

pub(super) fn reply(op: &str, result: Result<Value, String>, location: Option<String>) -> Response {
    match result {
        Ok(_) if op == "delete" => StatusCode::NO_CONTENT.into_response(),
        Ok(v) if op == "create" => {
            let location = location
                .unwrap_or_default()
                .replace("{id}", &v["id"].to_string());
            (
                StatusCode::CREATED,
                [(header::LOCATION, location)],
                Json(json!({"data": v})),
            )
                .into_response()
        }
        Ok(v) => Json(json!({"data": v})).into_response(),
        Err(e) => tool_error(op, e),
    }
}

pub async fn create_list(
    State(state): State<WebState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    let f = match fields(&body, &["name", "date"]) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let result = tools::call(&state.db, "shopping_lists_create", Value::Object(f));
    reply("create", result, Some("/shopping/{id}".into()))
}

pub async fn update_list(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    let mut set = match fields(&body, &["name", "date", "done"]) {
        Ok(f) => f,
        Err(r) => return r,
    };
    if set.get("date").is_some_and(Value::is_null) {
        set.remove("date");
    }
    let result = tools::call(
        &state.db,
        "shopping_lists_update",
        json!({"id": id, "set": set}),
    );
    reply("update", result, None)
}

pub async fn delete_list(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    reply(
        "delete",
        tools::call(&state.db, "shopping_lists_delete", json!({"id": id})),
        None,
    )
}

pub async fn add_item(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    let mut f = match fields(&body, &["item", "qty", "price"]) {
        Ok(f) => f,
        Err(r) => return r,
    };
    f.insert("list_id".into(), json!(id));
    let result = tools::call(&state.db, "shopping_items_create", Value::Object(f));
    reply("create", result, Some(format!("/shopping/{id}")))
}

pub async fn update_item(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path((_, item)): Path<(i64, i64)>,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    let set = match fields(&body, &["item", "qty", "price", "status"]) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let result = tools::call(
        &state.db,
        "shopping_items_update",
        json!({"id": item, "set": set}),
    );
    reply("update", result, None)
}

pub async fn delete_item(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path((_, item)): Path<(i64, i64)>,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    reply(
        "delete",
        tools::call(&state.db, "shopping_items_delete", json!({"id": item})),
        None,
    )
}
