//! Card writes from the web UI, as JSON over the session cookie (called by static/app.js).
//!
//! | Route                                   | Reply                          |
//! |-----------------------------------------|--------------------------------|
//! | POST   /cards                           | 201 {data} + Location          |
//! | PATCH  /cards/{id}                      | 200 {data}                     |
//! | DELETE /cards/{id}                      | 204                            |
//! | POST   /cards/{id}/charges              | 201 {data}                     |
//! | PATCH  /cards/{id}/charges/{charge}     | 200 {data}                     |
//! | DELETE /cards/{id}/charges/{charge}     | 204                            |
//!
//! Errors are {errors: [..]} like the shopping routes.

use super::WebState;
use super::shopping::{fields, reply, signed_in};
use crate::tools;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{Value, json};

const CARD_FIELDS: [&str; 5] = ["name", "last4", "closing_day", "due_day", "credit_limit"];
const CHARGE_FIELDS: [&str; 4] = ["description", "amount", "installments", "date"];

pub async fn create_card(
    State(state): State<WebState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    match fields(&body, &CARD_FIELDS) {
        Ok(f) => reply(
            "create",
            tools::call(&state.db, "cards_create", Value::Object(f)),
            Some("/cards/{id}".into()),
        ),
        Err(r) => r,
    }
}

pub async fn update_card(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    match fields(&body, &CARD_FIELDS) {
        Ok(set) => reply(
            "update",
            tools::call(&state.db, "cards_update", json!({"id": id, "set": set})),
            None,
        ),
        Err(r) => r,
    }
}

pub async fn delete_card(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    reply(
        "delete",
        tools::call(&state.db, "cards_delete", json!({"id": id})),
        None,
    )
}

pub async fn add_charge(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    let mut f = match fields(&body, &CHARGE_FIELDS) {
        Ok(f) => f,
        Err(r) => return r,
    };
    f.insert("card_id".into(), json!(id));
    reply(
        "create",
        tools::call(&state.db, "card_charges_create", Value::Object(f)),
        Some(format!("/cards/{id}")),
    )
}

pub async fn update_charge(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path((_, charge)): Path<(i64, i64)>,
    body: Bytes,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    match fields(&body, &CHARGE_FIELDS) {
        Ok(set) => reply(
            "update",
            tools::call(
                &state.db,
                "card_charges_update",
                json!({"id": charge, "set": set}),
            ),
            None,
        ),
        Err(r) => r,
    }
}

pub async fn delete_charge(
    State(state): State<WebState>,
    headers: HeaderMap,
    Path((_, charge)): Path<(i64, i64)>,
) -> Response {
    if let Err(r) = signed_in(&state, &headers) {
        return r;
    }
    reply(
        "delete",
        tools::call(&state.db, "card_charges_delete", json!({"id": charge})),
        None,
    )
}
