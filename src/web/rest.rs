//! JSON writes from the web UI for the simple household tables, over the session cookie
//! (called by static/app.js). Each table gets POST {base}, PATCH {base}/{id}, DELETE {base}/{id}:
//! 201 {data} + Location, 200 {data}, 204; errors are {errors: [..]} like the shopping routes.

use super::WebState;
use super::shopping::{fields, reply, signed_in};
use crate::tools;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{Value, json};

/// create / update / delete on `{resource}_{op}`; `id` is None for create.
fn write(
    state: &WebState,
    headers: &HeaderMap,
    (resource, allowed, page): (&str, &[&str], &str),
    op: &str,
    id: Option<i64>,
    body: &Bytes,
) -> Response {
    if let Err(r) = signed_in(state, headers) {
        return r;
    }
    let input = match (op, id) {
        ("delete", Some(id)) => json!({"id": id}),
        (_, id) => match fields(body, allowed) {
            Ok(f) => match id {
                Some(id) => json!({"id": id, "set": f}),
                None => Value::Object(f),
            },
            Err(r) => return r,
        },
    };
    let location = (op == "create").then(|| page.to_string());
    reply(
        op,
        tools::call(&state.db, &format!("{resource}_{op}"), input),
        location,
    )
}

/// The three handlers of one table: (tool prefix, writable fields, page to return to).
macro_rules! rest {
    ($add:ident, $update:ident, $delete:ident, $table:expr) => {
        pub async fn $add(State(s): State<WebState>, h: HeaderMap, body: Bytes) -> Response {
            write(&s, &h, $table, "create", None, &body)
        }

        pub async fn $update(
            State(s): State<WebState>,
            h: HeaderMap,
            Path(id): Path<i64>,
            body: Bytes,
        ) -> Response {
            write(&s, &h, $table, "update", Some(id), &body)
        }

        pub async fn $delete(
            State(s): State<WebState>,
            h: HeaderMap,
            Path(id): Path<i64>,
        ) -> Response {
            write(&s, &h, $table, "delete", Some(id), &Bytes::new())
        }
    };
}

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

/// POST /pots/{id}/move {"amount": "300,00", "out": "true"?}: money into (or out of) a pot.
pub async fn move_pot(
    State(s): State<WebState>,
    h: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    let user = match super::session::user(&s, &h) {
        Ok((_, u)) => u,
        Err(_) => return crate::api::errors(axum::http::StatusCode::UNAUTHORIZED, "sign in first"),
    };
    let f = match fields(&body, &["amount", "out", "description"]) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let amount = f.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
    let out = matches!(f.get("out"), Some(Value::Bool(true)))
        || f.get("out").and_then(Value::as_str) == Some("true");
    match tools::call(
        &s.db,
        "pots_move",
        json!({"pot_id": id, "amount": if out { -amount } else { amount }, "description": f.get("description")}),
    ) {
        // Taking out more than is saved is not a bad value: say why, in the user's words.
        Err(e) if e.starts_with("only ") => crate::api::errors(
            axum::http::StatusCode::CONFLICT,
            crate::i18n::t(&user.locale, "pots.not_enough"),
        ),
        result => reply("update", result, None),
    }
}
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

/// PATCH /cards/{id}/bills/{month} {"paid": bool}: marks a card's bill of a month.
pub async fn pay_card(
    State(s): State<WebState>,
    h: HeaderMap,
    Path((id, month)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    pay(&s, &h, "cards_pay", id, month, &body)
}

/// PATCH /balance/incomes/{id}/months/{month} {"paid": bool}: marks one month of an income received.
pub async fn receive_income(
    State(s): State<WebState>,
    h: HeaderMap,
    Path((id, month)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    pay(&s, &h, "incomes_receive", id, month, &body)
}

/// PATCH /fixed/{id}/months/{month} {"paid": bool}: marks one month of a fixed bill.
pub async fn pay_fixed(
    State(s): State<WebState>,
    h: HeaderMap,
    Path((id, month)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    pay(&s, &h, "fixed_bills_pay", id, month, &body)
}

fn pay(s: &WebState, h: &HeaderMap, tool: &str, id: i64, month: String, body: &Bytes) -> Response {
    if let Err(r) = signed_in(s, h) {
        return r;
    }
    let f = match fields(body, &["paid"]) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let paid = matches!(f.get("paid"), Some(Value::Bool(true)))
        || f.get("paid").and_then(Value::as_str) == Some("true");
    reply(
        "update",
        tools::call(&s.db, tool, json!({"id": id, "month": month, "paid": paid})),
        None,
    )
}
