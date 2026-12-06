//! HTTP adapter: REST routes mapped one-to-one onto `tools::call`.
//!
//! | Route                         | Tool                                   |
//! |-------------------------------|----------------------------------------|
//! | GET    /api/{resource}?query  | {resource}_list (ListQuery)            |
//! | POST   /api/{resource}        | {resource}_create                      |
//! | PATCH  /api/{resource}/{id}   | {resource}_update {id, set: body}      |
//! | PUT    /api/{resource}/{id}   | {resource}_update {id, set: body}      |
//! | DELETE /api/{resource}/{id}   | {resource}_delete {id}                 |
//!
//! Replies: 200 {data}, 201 {data} + Location, 204 on delete; errors are {errors: [..]} with
//! 400 (malformed request), 404 (unknown route or id) or 422 (well-formed but invalid).
//! | GET    /api/report?month=     | report                                 |

use crate::domain::ListQuery;
use crate::store::Db;
use crate::tools;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use tower_http::trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer};
use tracing::Level;

#[cfg(test)]
mod tests;

pub fn router(db: Db) -> Router {
    Router::new()
        .route("/api/report", get(report))
        .route("/api/{resource}", get(list).post(create))
        .route(
            "/api/{resource}/{id}",
            patch(update).put(update).delete(remove),
        )
        .with_state(db)
        .layer(
            TraceLayer::new_for_http()
                .on_request(DefaultOnRequest::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
}

fn run(db: &Db, resource: &str, op: &str, args: Value) -> Response {
    match tools::call(db, &format!("{resource}_{op}"), args) {
        Err(e) if e.starts_with("unknown tool") => {
            errors(StatusCode::NOT_FOUND, format!("no route for {resource}"))
        }
        Ok(v) if op == "list" => Json(v).into_response(),
        result => reply(op, result, &format!("/api/{resource}/{{id}}")),
    }
}

/// A write's reply: 201 {data} + Location (`{id}` filled in) on create, 204 on delete,
/// 200 {data} otherwise; errors through [`tool_error`].
pub fn reply(op: &str, result: Result<Value, String>, location: &str) -> Response {
    match result {
        Ok(_) if op == "delete" => StatusCode::NO_CONTENT.into_response(),
        Ok(v) if op == "create" => (
            StatusCode::CREATED,
            [(
                header::LOCATION,
                location.replace("{id}", &v["id"].to_string()),
            )],
            Json(json!({"data": v})),
        )
            .into_response(),
        Ok(v) => Json(json!({"data": v})).into_response(),
        Err(e) => tool_error(op, e),
    }
}

/// A tool error as a reply: missing ids are 404, bad queries 400, invalid bodies 422.
pub fn tool_error(op: &str, e: String) -> Response {
    let status = if e.ends_with("not found") {
        StatusCode::NOT_FOUND
    } else if op == "list" {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    errors(status, e)
}

pub fn errors(status: StatusCode, e: impl Into<String>) -> Response {
    (status, Json(json!({"errors": [e.into()]}))).into_response()
}

/// Parses a JSON body ourselves so malformed JSON gets the same {errors} shape (400).
pub fn json_body<T: serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body)
        .map_err(|e| errors(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")))
}

async fn list(
    State(db): State<Db>,
    Path(resource): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    let args = serde_json::to_value(q).unwrap_or_default();
    run(&db, &resource, "list", args)
}

async fn create(
    State(db): State<Db>,
    Path(resource): Path<String>,
    body: Bytes,
) -> Result<Response, Response> {
    Ok(run(&db, &resource, "create", json_body(&body)?))
}

async fn update(
    State(db): State<Db>,
    Path((resource, id)): Path<(String, i64)>,
    body: Bytes,
) -> Result<Response, Response> {
    let set: Map<String, Value> = json_body(&body)?;
    Ok(run(&db, &resource, "update", json!({"id": id, "set": set})))
}

async fn remove(State(db): State<Db>, Path((resource, id)): Path<(String, i64)>) -> Response {
    run(&db, &resource, "delete", json!({"id": id}))
}

async fn report(State(db): State<Db>, Query(q): Query<HashMap<String, String>>) -> Response {
    match tools::call(&db, "report", json!(q)) {
        Ok(v) => Json(v).into_response(),
        Err(e) => errors(StatusCode::BAD_REQUEST, e),
    }
}
