use super::*;
use crate::store::open;
use crate::tools;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn rpc(app: &axum::Router, method: &str, params: Value) -> Value {
    let req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(Body::from(
            json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not json: {}", String::from_utf8_lossy(&bytes)))
}

fn app() -> (axum::Router, crate::store::Db) {
    let db = open(":memory:", "").unwrap();
    (
        axum::Router::new().nest_service("/mcp", service(db.clone(), "http://localhost:9070")),
        db,
    )
}

#[tokio::test]
async fn lists_every_registry_tool_with_its_schema() {
    let (app, _) = app();
    let res = rpc(&app, "tools/list", json!({})).await;
    let listed = res["result"]["tools"].as_array().unwrap();
    let specs = tools::specs();
    assert_eq!(listed.len(), specs.len());
    for spec in specs {
        let t = listed.iter().find(|t| t["name"] == spec.name).unwrap();
        assert_eq!(t["inputSchema"], spec.schema);
    }
}

#[tokio::test]
async fn call_returns_exactly_what_the_registry_returns() {
    let (app, db) = app();
    let res = rpc(
        &app,
        "tools/call",
        json!({"name": "shopping_items_create", "arguments": {"item": "coffee"}}),
    )
    .await;
    assert_eq!(res["result"]["isError"], false);
    let expected = tools::call(&db, "shopping_items_list", json!({})).unwrap()["data"][0].clone();
    assert_eq!(res["result"]["structuredContent"], expected);
}

#[tokio::test]
async fn call_errors_are_tool_errors() {
    let (app, _) = app();
    let res = rpc(
        &app,
        "tools/call",
        json!({"name": "expenses_list", "arguments": {"fields": "secret"}}),
    )
    .await;
    assert_eq!(res["result"]["isError"], true);
    assert!(
        res["result"]["structuredContent"]["error"]
            .as_str()
            .unwrap()
            .contains("secret")
    );
}

#[tokio::test]
async fn initialize_returns_the_usage_guide_as_server_instructions() {
    let (app, _) = app();
    let res = rpc(
        &app,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
    )
    .await;
    let instructions = res["result"]["instructions"].as_str().unwrap_or_default();
    assert_eq!(instructions, tools::GUIDE);
    assert!(instructions.contains("BRL"));
}

#[tokio::test]
async fn accepts_the_public_url_host_and_rejects_unknown_hosts() {
    let db = open(":memory:", "").unwrap();
    let app = axum::Router::new().nest_service("/mcp", service(db, "http://workbox.example:9070"));
    let status = |host: &'static str| {
        let app = app.clone();
        async move {
            let req = Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("host", host)
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}})
                        .to_string(),
                ))
                .unwrap();
            app.oneshot(req).await.unwrap().status()
        }
    };
    assert!(status("workbox.example:9070").await.is_success());
    assert!(status("localhost:9070").await.is_success());
    assert!(!status("evil.example").await.is_success());
}
