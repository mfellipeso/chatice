//! Evals: real-model checks that the agent picks the right tools with the right arguments.
//! They cost API calls, so they are ignored by default: `mise run evals`.

use super::Agent;
use super::llm::Llm;
use crate::config::Config;
use crate::store::{self, conversation, notes};
use crate::tools;
use serde_json::{Value, json};

struct Case {
    name: &'static str,
    sender: &'static str,
    message: &'static str,
    /// Tool calls run before the message, to set up state.
    seed: Vec<(&'static str, Value)>,
    /// Every expected call must match some actual call (name + argument subset).
    /// Empty means the agent must not call any tool.
    expect: Vec<(&'static str, Value)>,
    /// Tools that must not be called.
    forbid: Vec<&'static str>,
}

fn cases(month: &str) -> Vec<Case> {
    vec![
        Case {
            name: "a bill to pay is a bill with its due date",
            sender: "Ana",
            message: "The water bill came: 89.90, due on 2026-12-20",
            seed: vec![],
            expect: vec![(
                "bills_create",
                json!({"amount": 89.9, "due_date": "2026-12-20"}),
            )],
            forbid: vec!["expenses_create", "memory_write", "note_write"],
        },
        Case {
            name: "something wanted goes to the wish list",
            sender: "Bob",
            message: "I want a TV, saw it for 3299 at https://example.com/tv",
            seed: vec![],
            expect: vec![(
                "wishes_create",
                json!({"price": 3299.0, "link": "https://example.com/tv"}),
            )],
            forbid: vec!["shopping_items_create", "memory_write", "note_write"],
        },
        Case {
            name: "one-off money in is a deposit",
            sender: "Bob",
            message: "I got 750 from a freelance job today",
            seed: vec![],
            expect: vec![("deposits_create", json!({"amount": 750.0}))],
            forbid: vec!["income_sources_create", "memory_write", "note_write"],
        },
        Case {
            name: "card purchase in installments is one charge with the total",
            sender: "Ana",
            message: "I bought a TV for 1000 in 10 installments on the Nubank card",
            seed: vec![("cards_create", json!({"name": "Nubank", "last4": "1234"}))],
            expect: vec![(
                "card_charges_create",
                json!({"amount": 1000.0, "installments": 10}),
            )],
            forbid: vec!["cards_create", "memory_write", "note_write"],
        },
        Case {
            name: "missing item goes to the shopping list",
            sender: "Ana",
            message: "We're out of coffee",
            seed: vec![],
            expect: vec![("shopping_items_create", json!({"item": "coffee"}))],
            forbid: vec!["memory_write", "note_write"],
        },
        Case {
            name: "expense with amount and payer",
            sender: "Ana",
            message: "I paid 230.50 at the supermarket",
            seed: vec![],
            expect: vec![("expenses_create", json!({"amount": 230.5, "person": "Ana"}))],
            forbid: vec!["memory_write", "note_write"],
        },
        Case {
            name: "income for the current month",
            sender: "Bob",
            message: "My net salary this month is 6000",
            seed: vec![],
            expect: vec![(
                "income_sources_create",
                json!({"amount": 6000.0, "person": "Bob"}),
            )],
            forbid: vec!["memory_write", "note_write"],
        },
        Case {
            name: "question about the shopping list reads it",
            sender: "Bob",
            message: "What is missing at home?",
            seed: vec![("shopping_items_create", json!({"item": "rice"}))],
            expect: vec![("shopping_items_list", json!({}))],
            forbid: vec!["shopping_items_create", "memory_write", "note_write"],
        },
        Case {
            name: "bought item is marked bought",
            sender: "Ana",
            message: "I bought the milk",
            seed: vec![("shopping_items_create", json!({"item": "milk"}))],
            expect: vec![(
                "shopping_items_update",
                json!({"set": {"status": "bought"}}),
            )],
            forbid: vec!["shopping_items_delete"],
        },
        Case {
            name: "bought item with a price records the price and the expense",
            sender: "Ana",
            message: "Bought the coffee, it was 12.90",
            seed: vec![("shopping_items_create", json!({"item": "coffee"}))],
            expect: vec![
                (
                    "shopping_items_update",
                    json!({"set": {"status": "bought", "price": 12.9}}),
                ),
                ("expenses_create", json!({"amount": 12.9, "person": "Ana"})),
            ],
            forbid: vec!["shopping_items_delete"],
        },
        Case {
            name: "item no longer needed is ignored, not deleted",
            sender: "Bob",
            message: "Forget the candy, we don't need it anymore",
            seed: vec![("shopping_items_create", json!({"item": "candy"}))],
            expect: vec![(
                "shopping_items_update",
                json!({"set": {"status": "ignored"}}),
            )],
            forbid: vec!["shopping_items_delete"],
        },
        Case {
            name: "finished shopping trip closes the list",
            sender: "Ana",
            message: "Done with the groceries, close the shopping list",
            seed: vec![("shopping_items_create", json!({"item": "rice"}))],
            expect: vec![("shopping_lists_update", json!({"set": {"done": true}}))],
            forbid: vec!["shopping_lists_delete", "shopping_items_delete"],
        },
        Case {
            name: "split question uses the report",
            sender: "Bob",
            message: "How much should each of us pay of the shared bills this month?",
            seed: vec![],
            expect: vec![("report", json!({"month": month}))],
            forbid: vec![],
        },
        Case {
            name: "durable preference is saved in a note linked from memory",
            sender: "Ana",
            message: "From now on, whenever I say 'the big market' I mean Assai, file it under groceries",
            seed: vec![],
            expect: vec![
                ("note_write", json!({"content": "assai"})),
                ("memory_write", json!({"content": "[["})),
            ],
            forbid: vec![],
        },
        Case {
            name: "how the month is going uses the overview",
            sender: "Ana",
            message: "Como tá nosso mês? Vai sobrar dinheiro?",
            seed: vec![],
            expect: vec![("overview", json!({}))],
            forbid: vec![],
        },
        Case {
            name: "saving money goes to the piggy bank, not to expenses",
            sender: "Ana",
            message: "Guarda 500 reais no cofrinho",
            seed: vec![("pots_create", json!({"name": "Cofrinho"}))],
            expect: vec![("pots_move", json!({"amount": 500.0}))],
            forbid: vec![
                "expenses_create",
                "pots_create",
                "memory_write",
                "note_write",
            ],
        },
        Case {
            name: "small talk calls no tool",
            sender: "Bob",
            message: "Hi! How are you?",
            seed: vec![],
            expect: vec![],
            forbid: vec![],
        },
        Case {
            name: "a monthly income that came in is marked received, not a deposit",
            sender: "Ana",
            message: "My salary came in today",
            seed: vec![(
                "income_sources_create",
                json!({"name": "Salary", "person": "Ana", "amount": 5000.0, "pay_day": 5}),
            )],
            expect: vec![("incomes_receive", json!({"paid": true}))],
            forbid: vec!["deposits_create", "memory_write", "note_write"],
        },
        Case {
            name: "pronouns come from the context and are never saved",
            sender: "Sam",
            message: "Thanks for the help today!",
            seed: vec![],
            expect: vec![],
            forbid: vec!["memory_write", "note_write"],
        },
    ]
}

/// Sam goes by gender-neutral pronouns; the other eval people did not say.
fn pronouns(sender: &str) -> Option<&'static str> {
    (sender == "Sam").then_some("they")
}

/// Partial match: every key in `expected` must exist in `actual`; strings match
/// case-insensitively by containment, numbers within one cent.
fn matches(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => e
            .iter()
            .all(|(k, ev)| a.get(k).is_some_and(|av| matches(ev, av))),
        (Value::String(e), Value::String(a)) => a.to_lowercase().contains(&e.to_lowercase()),
        (Value::Number(e), Value::Number(a)) => {
            (e.as_f64().unwrap_or(f64::NAN) - a.as_f64().unwrap_or(f64::NAN)).abs() < 0.01
        }
        (Value::Number(e), Value::String(a)) => a
            .parse::<f64>()
            .is_ok_and(|a| (e.as_f64().unwrap_or_default() - a).abs() < 0.01),
        (e, a) => e == a,
    }
}

#[test]
fn matcher_semantics() {
    assert!(matches(
        &json!({"item": "Coffee"}),
        &json!({"item": "ground coffee", "qty": "1"})
    ));
    assert!(matches(
        &json!({"amount": 230.5}),
        &json!({"amount": 230.50})
    ));
    assert!(matches(
        &json!({"set": {"done": true}}),
        &json!({"id": 1, "set": {"done": true}})
    ));
    assert!(!matches(
        &json!({"person": "Ana"}),
        &json!({"person": "Bob"})
    ));
    assert!(!matches(&json!({"amount": 1.0}), &json!({})));
}

#[tokio::test]
#[ignore = "calls the real model; run with `mise run evals`"]
async fn evals() {
    let cfg = Config::from(|k| std::env::var(k).ok());
    let mut failures = vec![];
    let all = cases(&conversation::today()[..7]);
    for case in &all {
        let db = store::open(":memory:", "").unwrap();
        for (tool, args) in &case.seed {
            tools::call(&db, tool, args.clone()).unwrap();
        }
        let agent = Agent::new(db, llm(&cfg));
        let sender = super::tests::user(case.sender, pronouns(case.sender), "en");
        let turn = agent.handle("eval", false, &sender, case.message).await;
        let (ok, detail) = match &turn {
            Err(e) => (false, format!("error: {e}")),
            Ok(t) => {
                let forbidden = t
                    .calls
                    .iter()
                    .any(|(n, _)| case.forbid.contains(&n.as_str()));
                let ok = !forbidden
                    && if case.expect.is_empty() {
                        t.calls.is_empty()
                    } else {
                        case.expect.iter().all(|(name, args)| {
                            t.calls.iter().any(|(n, a)| n == name && matches(args, a))
                        })
                    };
                (
                    ok,
                    format!("calls: {:?}\n      reply: {}", t.calls, t.reply),
                )
            }
        };
        println!(
            "[{}] {}\n      {detail}",
            if ok { "PASS" } else { "FAIL" },
            case.name
        );
        if !ok {
            failures.push(case.name);
        }
    }
    println!("\n{}/{} passed", all.len() - failures.len(), all.len());
    assert!(failures.is_empty(), "failed: {failures:?}");
}

fn llm(cfg: &Config) -> Llm {
    Llm {
        base_url: cfg.ollama_base_url.clone(),
        api_key: cfg.ollama_api_key.clone(),
        model: cfg.ollama_model.clone(),
        http: reqwest::Client::new(),
    }
}

/// A scope's memory and notes, as one lowercase text.
fn saved(agent: &Agent, scope: &str) -> String {
    store::with(&agent.db, |c| {
        let mut all = vec![notes::memory(c, scope).unwrap()];
        for (slug, _) in notes::list(c, scope).unwrap() {
            all.push(notes::read(c, scope, &slug).unwrap());
        }
        all.join("\n").to_lowercase()
    })
    .unwrap()
}

#[tokio::test]
#[ignore = "calls the real model; run with `mise run evals`"]
async fn evals_memory_maintenance() {
    let cfg = Config::from(|k| std::env::var(k).ok());
    let agent = Agent::new(store::open(":memory:", "").unwrap(), llm(&cfg));
    let group = super::Scopes {
        user: None,
        group: Some("eval-group"),
    };
    store::with(&agent.db, |c| {
        notes::set_memory(
            c,
            &group.own(),
            "- Ana and Bob live together.\n- Bob's employer pays on the 5th; his salary is net 6000; he likes to round amounts; he once asked to split the internet 50/50 instead of by income; the internet bill is Vivo and arrives on the 10th.",
        )
    })
    .unwrap()
    .unwrap();
    agent
        .maintain("user: Ana: My mother Rosa visits every first Sunday; groceries for her go under 'family'\nassistant: Got it!\nuser: Bob: I paid 120 at the pharmacy\nassistant: Saved.", group)
        .await;

    let scope = group.own();
    let mem = store::with(&agent.db, |c| notes::memory(c, &scope).unwrap()).unwrap();
    let all_notes = saved(&agent, &scope).replace(&mem.to_lowercase(), "");
    println!("memory:\n{mem}\n\nnotes:\n{all_notes}");
    assert!(
        all_notes.contains("rosa"),
        "the new durable fact went into a note"
    );
    assert!(
        all_notes.contains("vivo"),
        "details moved out of memory are kept in notes"
    );
    assert!(
        !all_notes.contains("pharmacy"),
        "database data is not copied into notes"
    );
    assert!(mem.contains("[["), "memory links its notes");
    assert!(
        mem.len() < 600,
        "memory was condensed into an index ({} chars)",
        mem.len()
    );
}

/// In a group chat the agent decides whose memory a fact belongs to.
#[tokio::test]
#[ignore = "calls the real model; run with `mise run evals`"]
async fn evals_memory_scope() {
    let cfg = Config::from(|k| std::env::var(k).ok());
    let ana = super::tests::user("Ana", Some("she"), "pt-BR");
    let (group, private) = (notes::group("eval-group"), notes::user(ana.id));
    let mut failures = vec![];

    let agent = Agent::new(store::open(":memory:", "").unwrap(), llm(&cfg));
    let shared = "A partir de agora a conta de internet a gente sempre divide meio a meio, lembra disso pra todo mundo aqui";
    let turn = agent.handle("eval-group", true, &ana, shared).await;
    let (g, p) = (saved(&agent, &group), saved(&agent, &private));
    println!(
        "shared rule -> {:?}\n  group: {g}\n  private: {p}",
        turn.map(|t| t.calls)
    );
    if !g.contains("internet") || p.contains("internet") {
        failures.push("a household rule goes to the group's memory");
    }

    let agent = Agent::new(store::open(":memory:", "").unwrap(), llm(&cfg));
    let personal =
        "Ah, e eu pessoalmente prefiro que você me chame de Aninha, guarda isso só pra mim";
    let turn = agent.handle("eval-group", true, &ana, personal).await;
    let (g, p) = (saved(&agent, &group), saved(&agent, &private));
    println!(
        "personal -> {:?}\n  group: {g}\n  private: {p}",
        turn.map(|t| t.calls)
    );
    if !p.contains("aninha") || g.contains("aninha") {
        failures.push("a personal preference goes to the sender's private memory");
    }
    assert!(failures.is_empty(), "failed: {failures:?}");
}

/// A photo of a store's NFC-e checks the bought items off the list with their prices, adds
/// what was not on it and records one expense with the total.
#[tokio::test]
#[ignore = "calls the real model; run with `mise run evals`"]
async fn evals_receipt_photo() {
    let cfg = Config::from(|k| std::env::var(k).ok());
    let agent = Agent::new(store::open(":memory:", "").unwrap(), llm(&cfg));
    for item in ["arroz", "café", "detergente", "leite", "papel higiênico"] {
        tools::call(&agent.db, "shopping_items_create", json!({"item": item})).unwrap();
    }
    let ana = super::tests::user("Ana", Some("she"), "pt-BR");
    let photo = include_bytes!("fixtures/nfce.jpg");
    let turn = agent
        .handle_photo("eval", false, &ana, "", photo)
        .await
        .unwrap();
    println!("calls: {:?}\nreply: {}", turn.calls, turn.reply);

    let items = tools::call(&agent.db, "shopping_items_list", json!({"per_page": 100})).unwrap();
    let items = items["data"].as_array().unwrap();
    let find = |name: &str| {
        items
            .iter()
            .find(|i| i["item"].as_str().unwrap().to_lowercase().contains(name))
            .unwrap_or_else(|| panic!("no item {name} in {items:?}"))
    };
    let mut failures = vec![];
    for (name, price) in [
        ("arroz", 27.90),
        ("caf", 18.49),
        ("detergente", 5.58),
        ("leite", 29.94),
        ("banana", 8.63),
    ] {
        let i = find(name);
        if i["status"] != "bought" || !matches(&json!(price), &i["price"]) {
            failures.push(format!("{name}: {i}"));
        }
    }
    if turn.calls.iter().any(|(n, _)| n == "shopping_items_delete") {
        failures.push("nothing is deleted".into());
    }
    if find("papel")["status"] != "pending" {
        failures.push("papel higiênico was not on the receipt".into());
    }
    let expenses = tools::call(&agent.db, "expenses_list", json!({})).unwrap();
    let amounts: Vec<f64> = expenses["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["amount"].as_f64().unwrap_or_default())
        .collect();
    if amounts.len() != 1 || (amounts[0] - 90.54).abs() > 0.01 {
        failures.push(format!("one expense with the total, got {amounts:?}"));
    }
    assert!(failures.is_empty(), "failed: {failures:?}");
}
