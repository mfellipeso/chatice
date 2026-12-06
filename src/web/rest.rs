//! JSON writes from the web UI over the session cookie (called by static/app.js). Each table
//! gets POST {base}, PATCH {base}/{id}, DELETE {base}/{id}; child tables (card charges,
//! shopping items) live under their parent's path, which also fills their parent key.
//! Replies: 201 {data} + Location, 200 {data}, 204; errors are {errors: [..]}: 400 malformed,
//! 401 signed out, 404 unknown id, 422 invalid.

use super::WebState;
use super::session;
use crate::api::{errors, json_body, reply};
use crate::store::users::User;
use crate::tools;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value, json};

type Reply = Result<Response, Response>;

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

/// A checkbox value: true or "true".
fn flag(f: &Map<String, Value>, key: &str) -> bool {
    f.get(key).is_some_and(|v| v == true || v == "true")
}

/// (tool prefix, writable fields, page a create points to: `{id}` is the new row,
/// `{parent}` the parent row).
type Table = (&'static str, &'static [&'static str], &'static str);

/// create / update / delete on `{resource}_{op}`; `id` is None for create, `parent` is the
/// (key, id) a child row gets from the path.
fn write(
    state: &WebState,
    headers: &HeaderMap,
    (resource, allowed, page): Table,
    op: &str,
    parent: Option<(&str, i64)>,
    id: Option<i64>,
    body: &Bytes,
) -> Reply {
    signed_in(state, headers)?;
    let input = match id {
        Some(id) if op == "delete" => json!({"id": id}),
        Some(id) => {
            let mut set = fields(body, allowed)?;
            // A shopping list always has a day: blanking it keeps the old one.
            if resource == "shopping_lists" && set.get("date").is_some_and(Value::is_null) {
                set.remove("date");
            }
            json!({"id": id, "set": set})
        }
        None => {
            let mut f = fields(body, allowed)?;
            if let Some((key, pid)) = parent {
                f.insert(key.into(), json!(pid));
            }
            Value::Object(f)
        }
    };
    let location = page.replace("{parent}", &parent.map_or(0, |p| p.1).to_string());
    Ok(reply(
        op,
        tools::call(&state.db, &format!("{resource}_{op}"), input),
        &location,
    ))
}

/// The three handlers of one table; with a parent key the routes sit under `{parent}/`.
macro_rules! rest {
    ($add:ident, $update:ident, $delete:ident, $table:expr) => {
        pub async fn $add(State(s): State<WebState>, h: HeaderMap, body: Bytes) -> Reply {
            write(&s, &h, $table, "create", None, None, &body)
        }

        pub async fn $update(
            State(s): State<WebState>,
            h: HeaderMap,
            Path(id): Path<i64>,
            body: Bytes,
        ) -> Reply {
            write(&s, &h, $table, "update", None, Some(id), &body)
        }

        pub async fn $delete(
            State(s): State<WebState>,
            h: HeaderMap,
            Path(id): Path<i64>,
        ) -> Reply {
            write(&s, &h, $table, "delete", None, Some(id), &Bytes::new())
        }
    };
    ($add:ident, $update:ident, $delete:ident, $table:expr, $parent:literal) => {
        pub async fn $add(
            State(s): State<WebState>,
            h: HeaderMap,
            Path(pid): Path<i64>,
            body: Bytes,
        ) -> Reply {
            write(&s, &h, $table, "create", Some(($parent, pid)), None, &body)
        }

        pub async fn $update(
            State(s): State<WebState>,
            h: HeaderMap,
            Path((_, id)): Path<(i64, i64)>,
            body: Bytes,
        ) -> Reply {
            write(&s, &h, $table, "update", None, Some(id), &body)
        }

        pub async fn $delete(
            State(s): State<WebState>,
            h: HeaderMap,
            Path((_, id)): Path<(i64, i64)>,
        ) -> Reply {
            write(&s, &h, $table, "delete", None, Some(id), &Bytes::new())
        }
    };
}

rest!(
    add_list,
    update_list,
    delete_list,
    (
        "shopping_lists",
        &["name", "date", "done"],
        "/shopping/{id}"
    )
);
rest!(
    add_item,
    update_item,
    delete_item,
    (
        "shopping_items",
        &["item", "qty", "price", "status"],
        "/shopping/{parent}"
    ),
    "list_id"
);
rest!(
    add_card,
    update_card,
    delete_card,
    (
        "cards",
        &["name", "last4", "closing_day", "due_day", "credit_limit"],
        "/cards/{id}"
    )
);
rest!(
    add_charge,
    update_charge,
    delete_charge,
    (
        "card_charges",
        &["description", "amount", "installments", "date"],
        "/cards/{parent}"
    ),
    "card_id"
);
rest!(
    add_income,
    update_income,
    delete_income,
    (
        "income_sources",
        &["name", "person", "amount", "pay_day"],
        "/balance"
    )
);
rest!(
    add_deposit,
    update_deposit,
    delete_deposit,
    (
        "deposits",
        &["description", "person", "amount", "date"],
        "/balance"
    )
);
rest!(
    add_transaction,
    update_transaction,
    delete_transaction,
    (
        "transactions",
        &[
            "description",
            "amount",
            "date",
            "due_date",
            "category",
            "person",
            "paid",
            "type"
        ],
        "/transactions"
    )
);
rest!(
    add_pot,
    update_pot,
    delete_pot,
    ("pots", &["name", "target", "target_date"], "/pots")
);
rest!(
    add_fixed,
    update_fixed,
    delete_fixed,
    (
        "fixed_bills",
        &["name", "amount", "due_day", "method"],
        "/fixed"
    )
);
rest!(
    add_wish,
    update_wish,
    delete_wish,
    ("wishes", &["item", "link", "price", "bought"], "/wishes")
);

/// POST /pots/{id}/move {"amount": "300,00", "out": "true"?}: money into (or out of) a pot.
pub async fn move_pot(
    State(s): State<WebState>,
    h: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Reply {
    let user = signed_in(&s, &h)?;
    let f = fields(&body, &["amount", "out", "description"])?;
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

/// PATCH /cards/{id}/bills/{month} {"paid": bool}: marks a card's bill of a month.
pub async fn pay_card(
    State(s): State<WebState>,
    h: HeaderMap,
    Path((id, month)): Path<(i64, String)>,
    body: Bytes,
) -> Reply {
    pay(&s, &h, "cards_pay", id, month, &body)
}

/// PATCH /balance/incomes/{id}/months/{month} {"paid": bool}: marks one month of an income received.
pub async fn receive_income(
    State(s): State<WebState>,
    h: HeaderMap,
    Path((id, month)): Path<(i64, String)>,
    body: Bytes,
) -> Reply {
    pay(&s, &h, "incomes_receive", id, month, &body)
}

/// PATCH /fixed/{id}/months/{month} {"paid": bool}: marks one month of a fixed bill.
pub async fn pay_fixed(
    State(s): State<WebState>,
    h: HeaderMap,
    Path((id, month)): Path<(i64, String)>,
    body: Bytes,
) -> Reply {
    pay(&s, &h, "fixed_bills_pay", id, month, &body)
}

fn pay(s: &WebState, h: &HeaderMap, tool: &str, id: i64, month: String, body: &Bytes) -> Reply {
    signed_in(s, h)?;
    let paid = flag(&fields(body, &["paid"])?, "paid");
    Ok(reply(
        "update",
        tools::call(&s.db, tool, json!({"id": id, "month": month, "paid": paid})),
        "",
    ))
}
