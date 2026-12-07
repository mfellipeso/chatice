use super::llm::{Llm, Message};
use super::*;
use crate::store::{self, conversation, users::User};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Script = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

#[derive(Clone)]
struct Fake {
    script: Script,
    requests: Arc<Mutex<Vec<Value>>>,
}

/// Starts a fake Ollama server; `script` maps a request body to the assistant message.
pub(crate) async fn fake(
    script: impl Fn(&Value) -> Value + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    let f = Fake {
        script: Arc::new(script),
        requests: Arc::default(),
    };
    let requests = f.requests.clone();
    let app = Router::new()
        .route(
            "/api/chat",
            post(
                |State(f): State<Fake>, Json(body): Json<Value>| async move {
                    let message = (f.script)(&body);
                    f.requests.lock().unwrap().push(body);
                    Json(json!({"message": message, "done": true}))
                },
            ),
        )
        .with_state(f);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, requests)
}

/// A household user for agent tests: Ana is user 1, anyone else user 2.
pub(crate) fn user(name: &str, pronouns: Option<&str>, locale: &str) -> User {
    User {
        id: if name == "Ana" { 1 } else { 2 },
        username: name.to_lowercase(),
        display_name: name.into(),
        locale: locale.into(),
        pronouns: pronouns.map(Into::into),
    }
}

fn ana() -> User {
    user("Ana", None, "pt-BR")
}

/// The stored memory of `scope`.
fn mem(a: &Agent, scope: &str) -> String {
    store::with(&a.db, |c| notes::memory(c, scope).unwrap()).unwrap()
}

pub(crate) fn agent(url: String) -> Agent {
    let llm = Llm {
        base_url: url,
        api_key: "k".into(),
        model: "m".into(),
        http: reqwest::Client::new(),
    };
    let mut a = Agent::new(store::open(":memory:", "").unwrap(), llm);
    a.max_steps = 4;
    a
}

fn tool_call(name: &str, args: Value) -> Value {
    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": args}}]})
}

fn text(s: &str) -> Value {
    json!({"role": "assistant", "content": s})
}

/// Answers with a tool call on the first request of a turn and with text once a tool result is present.
fn call_then(name: &'static str, args: Value, reply: &'static str) -> impl Fn(&Value) -> Value {
    move |req| {
        let last = req["messages"].as_array().unwrap().last().unwrap();
        if last["role"] == "tool" {
            text(reply)
        } else {
            tool_call(name, args.clone())
        }
    }
}

fn roles(req: &Value) -> Vec<String> {
    req["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn runs_tool_calls_and_returns_final_reply() {
    let (url, requests) = fake(call_then(
        "shopping_items_create",
        json!({"item": "coffee"}),
        "Added.",
    ))
    .await;
    let a = agent(url);
    let turn = a
        .handle("chat", false, &ana(), "out of coffee")
        .await
        .unwrap();
    assert_eq!(turn.reply, "Added.");
    assert_eq!(
        turn.calls,
        vec![(
            "shopping_items_create".to_string(),
            json!({"item": "coffee"})
        )]
    );
    let listed = crate::tools::call(&a.db, "shopping_items_list", json!({})).unwrap();
    assert_eq!(listed["data"][0]["item"], "coffee");

    let reqs = requests.lock().unwrap();
    assert_eq!(reqs[0]["model"], "m");
    assert_eq!(reqs[0]["stream"], false);
    let names: Vec<&str> = reqs[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "memory_read",
            "memory_write",
            "note_list",
            "note_read",
            "note_write",
            "tool_search",
            "tool_use"
        ],
        "registry tools are found on demand, not sent on every round"
    );
    assert_eq!(reqs[0]["tools"][0]["type"], "function");
    assert_eq!(
        reqs[1]["messages"].as_array().unwrap().last().unwrap()["tool_name"],
        "shopping_items_create"
    );
}

#[tokio::test]
async fn tool_errors_are_fed_back_to_the_model() {
    let (url, requests) = fake(call_then(
        "expenses_list",
        json!({"fields": "secret"}),
        "Sorry.",
    ))
    .await;
    let turn = agent(url)
        .handle("chat", false, &ana(), "list")
        .await
        .unwrap();
    assert_eq!(turn.reply, "Sorry.");
    let reqs = requests.lock().unwrap();
    let tool_msg = reqs[1]["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(tool_msg.contains("error") && tool_msg.contains("secret"));
}

#[tokio::test]
async fn stops_after_max_steps() {
    let (url, requests) = fake(|_| tool_call("shopping_items_list", json!({}))).await;
    let turn = agent(url)
        .handle("chat", false, &ana(), "loop")
        .await
        .unwrap();
    assert_eq!(turn.calls.len(), 4);
    assert!(!turn.reply.is_empty());
    // 4 tool rounds plus one final request without tools to force a text answer.
    assert_eq!(requests.lock().unwrap().len(), 5);
}

#[tokio::test]
async fn history_keeps_only_user_and_assistant_text_per_chat() {
    let (url, requests) = fake(call_then(
        "shopping_items_list",
        json!({}),
        "Nothing missing.",
    ))
    .await;
    let a = agent(url);
    a.handle("group", false, &ana(), "what is missing?")
        .await
        .unwrap();
    a.handle("group", false, &user("Bob", None, "pt-BR"), "and now?")
        .await
        .unwrap();
    a.handle("private", false, &user("Bob", None, "pt-BR"), "hi")
        .await
        .unwrap();

    let reqs = requests.lock().unwrap();
    // Second message in "group": system, previous user, previous assistant, new user.
    assert_eq!(
        roles(&reqs[2]),
        vec!["system", "system", "user", "assistant", "user"]
    );
    assert_eq!(reqs[2]["messages"][2]["content"], "Ana: what is missing?");
    assert_eq!(reqs[2]["messages"][3]["content"], "Nothing missing.");
    // "private" does not see the group.
    assert_eq!(roles(&reqs[4]), vec!["system", "system", "user"]);
}

#[tokio::test]
async fn compacts_history_with_a_summary() {
    let (url, requests) = fake(|req| {
        if req
            .get("tools")
            .is_none_or(|t| t.as_array().is_none_or(|t| t.is_empty()))
        {
            text("SUMMARY-1")
        } else {
            text("ok")
        }
    })
    .await;
    let mut a = agent(url);
    a.max_history = 4;
    a.keep = 2;
    for i in 0..3 {
        a.handle("chat", false, &ana(), &format!("msg {i}"))
            .await
            .unwrap();
    }
    {
        let c = a.db.lock().unwrap();
        assert_eq!(
            conversation::summary(&c, "chat").unwrap().as_deref(),
            Some("SUMMARY-1")
        );
        assert!(conversation::history(&c, "chat").unwrap().len() <= 4);
    }

    a.handle("chat", false, &ana(), "after").await.unwrap();
    let reqs = requests.lock().unwrap();
    let last = reqs.last().unwrap();
    assert!(
        last["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("SUMMARY-1")
    );
}

#[tokio::test]
async fn llm_failure_is_an_error_and_not_stored() {
    let a = agent("http://127.0.0.1:9".into());
    assert!(a.handle("chat", false, &ana(), "hi").await.is_err());
    let c = a.db.lock().unwrap();
    assert!(conversation::history(&c, "chat").unwrap().is_empty());
}

#[test]
fn message_roundtrips_ollama_shape() {
    let m: Message = serde_json::from_value(tool_call("x", json!({"a": 1}))).unwrap();
    assert_eq!(m.tool_calls[0].function.name, "x");
    let back = serde_json::to_value(Message::new("user", "hi")).unwrap();
    assert_eq!(back, json!({"role": "user", "content": "hi"}));
}

#[tokio::test]
async fn memory_write_persists_and_is_injected_into_the_prompt() {
    let (url, requests) = fake(call_then(
        "memory_write",
        json!({"content": "- Ana calls the market 'mercadinho'"}),
        "Noted.",
    ))
    .await;
    let a = agent(url);
    let turn = a
        .handle("chat", false, &ana(), "remember that")
        .await
        .unwrap();
    assert_eq!(turn.calls[0].0, "memory_write");
    assert_eq!(mem(&a, "user:1"), "- Ana calls the market 'mercadinho'");
    a.handle("chat", false, &ana(), "again").await.unwrap();
    let reqs = requests.lock().unwrap();
    let system = reqs.last().unwrap()["messages"][1]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(system.contains("mercadinho"));
}

#[tokio::test]
async fn memory_read_returns_the_file() {
    let (url, requests) = fake(call_then("memory_read", json!({}), "ok")).await;
    let a = agent(url);
    store::with(&a.db, |c| {
        notes::set_memory(c, "user:2", "- Bob pays the internet bill")
    })
    .unwrap()
    .unwrap();
    a.handle(
        "chat",
        false,
        &user("Bob", None, "pt-BR"),
        "what do you know?",
    )
    .await
    .unwrap();
    let reqs = requests.lock().unwrap();
    let tool_msg = reqs[1]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(tool_msg["tool_name"], "memory_read");
    assert!(
        tool_msg["content"]
            .as_str()
            .unwrap()
            .contains("internet bill")
    );
}

#[tokio::test]
async fn turns_llm_rounds_and_memory_writes_are_logged() {
    let (_guard, logs) = crate::logging::capture::start();
    let (url, _) = fake(call_then(
        "memory_write",
        json!({"content": "- note"}),
        "Done.",
    ))
    .await;
    agent(url)
        .handle("group-1", false, &ana(), "remember")
        .await
        .unwrap();

    // Logs carry sizes and a keyed hash of the chat, never texts, names or chat ids.
    let received = logs.events("message received");
    assert_eq!(received[0]["chat"], &crate::auth::mac("group-1")[..12]);
    assert_eq!(received[0]["user"], 1);
    assert_eq!(received[0]["chars"], 8);
    assert!(received[0].get("text").is_none() && received[0].get("sender").is_none());
    assert_eq!(logs.events("llm round").len(), 2);
    assert!(logs.events("llm round")[0]["ms"].is_number());
    assert_eq!(logs.events("memory written").len(), 1);
    let replied = logs.events("reply sent");
    assert!(replied[0].get("reply").is_none());
    assert_eq!(replied[0]["chars"], 5);
    assert_eq!(replied[0]["tool_calls"], 1);
}

#[tokio::test]
async fn llm_failures_are_logged_as_errors() {
    let (_guard, logs) = crate::logging::capture::start();
    agent("http://127.0.0.1:9".into())
        .handle("c", false, &ana(), "hi")
        .await
        .unwrap_err();
    let failed = logs.events("turn failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["level"], "ERROR");
}

#[tokio::test]
async fn variable_context_goes_last_so_the_prompt_prefix_stays_cacheable() {
    let (url, requests) = fake(|_| text("ok")).await;
    let a = agent(url);
    a.handle("chat", false, &ana(), "first").await.unwrap();
    a.handle("chat", false, &user("Bob", Some("they"), "en"), "second")
        .await
        .unwrap();
    let reqs = requests.lock().unwrap();
    let msgs = |i: usize| reqs[i]["messages"].as_array().unwrap().clone();

    // The static system prompt never changes and carries no per-turn data.
    assert_eq!(msgs(0)[0], msgs(1)[0]);
    let system = msgs(0)[0]["content"].as_str().unwrap().to_string();
    assert!(!system.contains("Ana") && !system.contains("pt-BR"));

    // Turn 2 starts with turn 1's messages exactly as they were sent (prefix-stable),
    // except the volatile context block, which is not stored.
    let second = msgs(1);
    assert_eq!(second[2]["content"], "Ana: first");
    assert_eq!(second[3]["content"], "ok");

    // The last message carries the context: time, sender and reply language.
    let last = second.last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(last.ends_with("Bob: second"), "{last}");
    assert!(last.contains("sender: Bob"));
    assert!(last.contains("reply_language: en"));
    assert!(last.contains("sender_pronouns: they/them"), "{last}");
    let first = msgs(0).last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        !first.contains("sender_pronouns"),
        "unset pronouns stay out"
    );
    assert!(last.contains(&conversation::today()));
}

#[tokio::test]
async fn note_write_creates_a_note_the_memory_can_link() {
    let (url, _) = fake(|req| {
        let msgs = req["messages"].as_array().unwrap();
        let tools_done = msgs.iter().filter(|m| m["role"] == "tool").count();
        match tools_done {
            0 => tool_call(
                "note_write",
                json!({"slug": "market", "content": "# Markets\nBig market = Assai"}),
            ),
            1 => tool_call(
                "memory_write",
                json!({"content": "- Market names: [[market]]"}),
            ),
            _ => text("Noted."),
        }
    })
    .await;
    let a = agent(url);
    a.handle("chat", false, &ana(), "the big market is Assai")
        .await
        .unwrap();
    let market = store::with(&a.db, |c| notes::read(c, "user:1", "market")).unwrap();
    assert_eq!(market.unwrap(), "# Markets\nBig market = Assai");
    assert_eq!(mem(&a, "user:1"), "- Market names: [[market]]");
}

#[tokio::test]
async fn memory_write_rejects_links_to_missing_notes() {
    let (url, requests) = fake(call_then(
        "memory_write",
        json!({"content": "- see [[nowhere]]"}),
        "ok",
    ))
    .await;
    let a = agent(url);
    a.handle("chat", false, &ana(), "remember").await.unwrap();
    assert!(mem(&a, "user:1").is_empty());
    let reqs = requests.lock().unwrap();
    let out = reqs[1]["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        out.contains("nowhere") && out.contains("note_write"),
        "{out}"
    );
}

#[tokio::test]
async fn note_list_and_read_return_notes() {
    let (url, requests) = fake(|req| {
        let msgs = req["messages"].as_array().unwrap();
        match msgs.iter().filter(|m| m["role"] == "tool").count() {
            0 => tool_call("note_list", json!({})),
            1 => tool_call("note_read", json!({"slug": "bills"})),
            _ => text("ok"),
        }
    })
    .await;
    let a = agent(url);
    store::with(&a.db, |c| {
        notes::write(c, "user:2", "bills", "# Bills\nInternet: Bob")
    })
    .unwrap()
    .unwrap();
    a.handle("chat", false, &user("Bob", None, "pt-BR"), "what bills?")
        .await
        .unwrap();
    let reqs = requests.lock().unwrap();
    let tool_out = |i: usize| {
        reqs[i]["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(tool_out(1).contains("bills") && tool_out(1).contains("# Bills"));
    assert!(tool_out(2).contains("Internet: Bob"));
}

#[tokio::test]
async fn compaction_runs_a_maintenance_round_that_saves_notes_and_refactors_memory() {
    let (url, requests) = fake(|req| {
        let msgs = req["messages"].as_array().unwrap();
        let maintaining = msgs[0]["content"] == prompt::MAINTAIN;
        let has_tools = req
            .get("tools")
            .and_then(|t| t.as_array())
            .is_some_and(|t| !t.is_empty());
        if maintaining {
            match msgs.iter().filter(|m| m["role"] == "tool").count() {
                0 => tool_call(
                    "note_write",
                    json!({"slug": "people", "content": "# People\nAna is vegan"}),
                ),
                1 => tool_call(
                    "memory_write",
                    json!({"content": "- Household: [[people]]"}),
                ),
                _ => text("done"),
            }
        } else if has_tools {
            text("ok")
        } else {
            text("SUMMARY")
        }
    })
    .await;
    let mut a = agent(url);
    a.max_history = 4;
    a.keep = 2;
    store::with(&a.db, |c| {
        notes::set_memory(
            c,
            "user:1",
            "- Ana is vegan (long detail that belongs in a note)",
        )
    })
    .unwrap()
    .unwrap();
    a.handle("chat", false, &ana(), "I am vegan").await.unwrap();
    for i in 0..2 {
        a.handle("chat", false, &ana(), &format!("msg {i}"))
            .await
            .unwrap();
    }

    let reqs = requests.lock().unwrap();
    let maint = reqs
        .iter()
        .find(|r| r["messages"][0]["content"] == prompt::MAINTAIN)
        .expect("a maintenance round ran");
    let names: Vec<&str> = maint["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "memory_read",
            "memory_write",
            "note_list",
            "note_read",
            "note_write"
        ]
    );
    let input = maint["messages"][1]["content"].as_str().unwrap();
    assert!(
        input.contains("Ana: I am vegan"),
        "folded turns are shown: {input}"
    );
    assert!(
        input.contains("long detail"),
        "current memory is shown: {input}"
    );
    drop(reqs);
    let people = store::with(&a.db, |c| notes::read(c, "user:1", "people")).unwrap();
    assert_eq!(people.unwrap(), "# People\nAna is vegan");
    assert_eq!(mem(&a, "user:1"), "- Household: [[people]]");
}

#[test]
fn tool_search_ranks_regex_matches_by_score() {
    let hits = search_tools("bill", 5);
    let names: Vec<&str> = hits.iter().map(|h| h["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 5, "limit respected");
    assert!(
        names.iter().all(|n| n.contains("bill")),
        "name matches rank above description-only ones: {names:?}"
    );
    let scores: Vec<i64> = hits.iter().map(|h| h["score"].as_i64().unwrap()).collect();
    assert!(scores.is_sorted_by(|a, b| a >= b), "{scores:?}");

    let exact = search_tools("bills_create", 3);
    assert_eq!(exact[0]["name"], "bills_create", "an exact name wins");
    let alt = search_tools("^pots_(move|list)$", 5);
    let alt: Vec<&str> = alt.iter().map(|h| h["name"].as_str().unwrap()).collect();
    assert_eq!(alt, vec!["pots_list", "pots_move"], "a real regex");
    assert!(
        search_tools("((", 5).is_empty(),
        "a broken pattern is matched literally"
    );
    assert!(search_tools("zzzz-nothing", 5).is_empty());
}

#[tokio::test]
async fn tool_search_gives_schemas_and_tool_use_runs_the_registry_tool() {
    let (url, requests) = fake(|req| {
        let tools_done = req["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .count();
        match tools_done {
            0 => tool_call("tool_search", json!({"query": "^shopping_items_create$"})),
            1 => tool_call(
                "tool_use",
                json!({"name": "shopping_items_create", "arguments": {"item": "coffee"}}),
            ),
            _ => text("Added."),
        }
    })
    .await;
    let a = agent(url);
    let turn = a
        .handle("chat", false, &ana(), "out of coffee")
        .await
        .unwrap();
    assert_eq!(turn.reply, "Added.");
    assert_eq!(
        turn.calls[1],
        (
            "shopping_items_create".to_string(),
            json!({"item": "coffee"})
        ),
        "the call is recorded as the tool that ran"
    );
    let listed = crate::tools::call(&a.db, "shopping_items_list", json!({})).unwrap();
    assert_eq!(listed["data"][0]["item"], "coffee");
    let reqs = requests.lock().unwrap();
    let fetched: Value = serde_json::from_str(
        reqs[1]["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(fetched[0]["name"], "shopping_items_create");
    assert!(
        fetched[0]["parameters"]["properties"]["item"].is_object(),
        "each hit carries its input schema"
    );
}

#[tokio::test]
async fn group_memory_is_shared_and_private_memory_follows_its_owner() {
    let (url, requests) = fake(|req| {
        let msgs = req["messages"].as_array().unwrap();
        let asked = msgs.iter().rev().find(|m| m["role"] == "user").unwrap()["content"]
            .as_str()
            .unwrap()
            .ends_with("Ana: remember");
        if !asked {
            return text("ok");
        }
        match msgs.iter().filter(|m| m["role"] == "tool").count() {
            0 => tool_call(
                "memory_write",
                json!({"scope": "group", "content": "- Internet: split 50/50"}),
            ),
            1 => tool_call(
                "memory_write",
                json!({"scope": "user", "content": "- Ana likes round numbers"}),
            ),
            _ => text("Noted."),
        }
    })
    .await;
    let a = agent(url);
    let bob = user("Bob", None, "pt-BR");
    a.handle("g1", true, &ana(), "remember").await.unwrap();
    assert_eq!(mem(&a, "group:g1"), "- Internet: split 50/50");
    assert_eq!(mem(&a, "user:1"), "- Ana likes round numbers");
    a.handle("g1", true, &bob, "hi").await.unwrap();
    a.handle("dm-bob", false, &bob, "hi").await.unwrap();
    a.handle("g2", true, &ana(), "hi").await.unwrap();

    let reqs = requests.lock().unwrap();
    let sent = |i: usize| reqs[i]["messages"].to_string();
    // Requests 0-2 are Ana's turn; then Bob in g1, Bob in private, Ana in g2.
    assert!(sent(3).contains("split 50/50"), "the group sees its memory");
    assert!(
        !sent(3).contains("round numbers"),
        "but not Ana's private memory"
    );
    assert!(sent(3).contains("chat: group"));
    assert!(
        !sent(4).contains("split 50/50"),
        "private chats never see group memory"
    );
    assert!(sent(4).contains("chat: private"));
    assert!(
        sent(5).contains("round numbers"),
        "Ana's private memory follows her"
    );
    assert!(!sent(5).contains("split 50/50"), "g1's memory stays in g1");
}

#[tokio::test]
async fn photos_reach_the_model_but_only_a_marker_is_stored() {
    use base64::Engine;
    let (url, requests) = fake(|_| text("ok")).await;
    let a = agent(url);
    a.handle_photo("chat", false, &ana(), " ", b"fake-jpeg")
        .await
        .unwrap();
    a.handle_photo("chat", false, &ana(), "mercado", b"fake-jpeg")
        .await
        .unwrap();
    let reqs = requests.lock().unwrap();
    let last = reqs[0]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let sent = base64::engine::general_purpose::STANDARD.encode(b"fake-jpeg");
    assert_eq!(last["images"], json!([sent]));
    assert!(
        last["content"].as_str().unwrap().ends_with("Ana: [photo]"),
        "{last}"
    );
    let history = &reqs[1]["messages"];
    assert_eq!(history[2]["content"], "Ana: [photo]");
    assert!(
        history[2].get("images").is_none(),
        "images are never stored"
    );
    let second = reqs[1]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert!(
        second["content"]
            .as_str()
            .unwrap()
            .ends_with("Ana: mercado [photo]")
    );
}

#[tokio::test]
async fn the_group_scope_does_not_exist_in_private_chats() {
    let (url, requests) = fake(call_then(
        "memory_write",
        json!({"scope": "group", "content": "- x"}),
        "ok",
    ))
    .await;
    let a = agent(url);
    a.handle("dm", false, &ana(), "remember").await.unwrap();
    assert!(mem(&a, "user:1").is_empty() && mem(&a, "group:dm").is_empty());
    let reqs = requests.lock().unwrap();
    let out = reqs[1]["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
    assert!(out.contains("group chat"), "{out}");
}
