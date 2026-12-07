use super::*;
use crate::store::open;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn send(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn app() -> Router {
    router(open(":memory:", "").unwrap())
}

#[tokio::test]
async fn create_then_list_with_query_model() {
    let app = app();
    let (s, created) = send(
        &app,
        "POST",
        "/api/shopping_items",
        Some(json!({"item": "coffee"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(created["data"]["item"], "coffee");
    send(
        &app,
        "POST",
        "/api/shopping_items",
        Some(json!({"item": "milk"})),
    )
    .await;

    let (s, page) = send(
        &app,
        "GET",
        "/api/shopping_items?search=cof&fields=id,item&page=1&per_page=10&status=pending",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(page["total"], 1);
    assert_eq!(page["per_page"], 10);
    assert_eq!(
        page["data"][0],
        json!({"id": created["data"]["id"], "item": "coffee"})
    );
}

#[tokio::test]
async fn patch_and_delete_by_id() {
    let app = app();
    let (_, item) = send(
        &app,
        "POST",
        "/api/shopping_items",
        Some(json!({"item": "rice"})),
    )
    .await;
    let uri = format!("/api/shopping_items/{}", item["data"]["id"]);
    let (s, updated) = send(&app, "PATCH", &uri, Some(json!({"status": "bought"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(updated["data"]["status"], "bought");
    let (s, replaced) = send(&app, "PUT", &uri, Some(json!({"item": "brown rice"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(replaced["data"]["item"], "brown rice");
    let (s, body) = send(&app, "DELETE", &uri, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(body, Value::Null, "204 has no body");
    let (s, err) = send(&app, "DELETE", &uri, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(err["errors"][0].is_string());
}

#[tokio::test]
async fn income_sources_post_and_report_splits() {
    let app = app();
    let (s, _) = send(
        &app,
        "POST",
        "/api/income_sources",
        Some(json!({"name": "Salary", "person": "ana", "amount": 100.0})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, r) = send(&app, "GET", "/api/report?month=2026-12", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["month"], "2026-12");
}

#[tokio::test]
async fn errors_use_status_codes_and_an_errors_field() {
    let app = app();
    let (s, err) = send(&app, "GET", "/api/expenses?fields=secret", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(err["errors"][0].as_str().unwrap().contains("secret"));
    let (s, err) = send(&app, "GET", "/api/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(err["errors"][0].is_string());
    let (s, err) = send(&app, "POST", "/api/expenses", Some(json!({"amount": 1.0}))).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "valid JSON, invalid expense"
    );
    assert!(err["errors"][0].is_string());
    let req = Request::builder()
        .method("POST")
        .uri("/api/expenses")
        .header("content-type", "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let err: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(err["errors"][0].is_string());
    let (s, _) = send(
        &app,
        "PATCH",
        "/api/income_sources/1",
        Some(json!({"amount": 1.0})),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn http_requests_are_logged() {
    let (_guard, logs) = crate::logging::capture::start();
    send(&app(), "GET", "/api/shopping_items", None).await;
    let lines = logs.lines();
    assert!(
        lines
            .iter()
            .any(|l| l["uri"] == "/api/shopping_items" && l["method"] == "GET"),
        "{lines:?}"
    );
}
