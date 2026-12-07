use super::*;
use crate::store::open;
use serde_json::json;

fn db() -> Db {
    open(":memory:", "").unwrap()
}

fn expense(db: &Db, amount: f64, description: &str, person: &str, date: &str) -> Value {
    call(
        db,
        "expenses_create",
        json!({"amount": amount, "description": description, "category": "food", "person": person, "date": date}),
    )
    .unwrap()
}

#[test]
fn list_paginates_and_reports_total() {
    let db = db();
    for i in 0..3 {
        expense(&db, 10.0 + i as f64, "item", "ana", "2026-12-01");
    }
    let page = call(&db, "expenses_list", json!({"page": 2, "per_page": 2})).unwrap();
    assert_eq!(page["total"], 3);
    assert_eq!(page["page"], 2);
    assert_eq!(page["per_page"], 2);
    assert_eq!(page["data"].as_array().unwrap().len(), 1);
}

#[test]
fn list_searches_text_columns() {
    let db = db();
    expense(&db, 10.0, "supermarket run", "ana", "2026-12-01");
    expense(&db, 20.0, "gas station", "ana", "2026-12-01");
    let page = call(&db, "expenses_list", json!({"search": "market"})).unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["data"][0]["description"], "supermarket run");
}

#[test]
fn list_returns_only_requested_fields() {
    let db = db();
    expense(&db, 12.34, "x", "ana", "2026-12-01");
    let page = call(&db, "expenses_list", json!({"fields": "id,amount"})).unwrap();
    let row = page["data"][0].as_object().unwrap();
    assert_eq!(row.len(), 2);
    assert_eq!(row["amount"], 12.34);
}

#[test]
fn list_rejects_unknown_fields_and_sort() {
    let db = db();
    assert!(call(&db, "expenses_list", json!({"fields": "id,password"})).is_err());
    assert!(
        call(
            &db,
            "expenses_list",
            json!({"sort": "amount; DROP TABLE expenses"})
        )
        .is_err()
    );
}

#[test]
fn list_sorts_and_filters_by_month() {
    let db = db();
    expense(&db, 5.0, "a", "ana", "2026-11-30");
    expense(&db, 7.0, "b", "ana", "2026-12-01");
    expense(&db, 9.0, "c", "ana", "2026-12-02");
    let page = call(
        &db,
        "expenses_list",
        json!({"month": "2026-12", "sort": "-amount"}),
    )
    .unwrap();
    assert_eq!(page["total"], 2);
    assert_eq!(page["data"][0]["amount"], 9.0);
}

#[test]
fn create_applies_defaults() {
    let db = db();
    let row = call(
        &db,
        "expenses_create",
        json!({"amount": 1.5, "description": "bread", "category": "food", "person": "ana"}),
    )
    .unwrap();
    assert_eq!(row["shared"], true);
    assert_eq!(row["date"].as_str().unwrap().len(), 10);
    assert!(row["id"].as_i64().unwrap() > 0);
}

#[test]
fn create_requires_mandatory_fields() {
    let db = db();
    assert!(call(&db, "expenses_create", json!({"amount": 1.0})).is_err());
}

#[test]
fn update_changes_whitelisted_fields_only() {
    let db = db();
    let item = call(&db, "shopping_items_create", json!({"item": "coffee"})).unwrap();
    assert_eq!(item["status"], "pending");
    let id = item["id"].clone();
    let updated = call(
        &db,
        "shopping_items_update",
        json!({"id": id, "set": {"status": "bought"}}),
    )
    .unwrap();
    assert_eq!(updated["status"], "bought");
    assert!(
        call(
            &db,
            "shopping_items_update",
            json!({"id": id, "set": {"rowid": 9}})
        )
        .is_err()
    );
}

#[test]
fn update_converts_money() {
    let db = db();
    let e = expense(&db, 1.0, "x", "ana", "2026-12-01");
    let updated = call(
        &db,
        "expenses_update",
        json!({"id": e["id"], "set": {"amount": 2.5}}),
    )
    .unwrap();
    assert_eq!(updated["amount"], 2.5);
}

#[test]
fn delete_removes_row_and_errors_when_missing() {
    let db = db();
    let item = call(&db, "shopping_items_create", json!({"item": "milk"})).unwrap();
    call(&db, "shopping_items_delete", json!({"id": item["id"]})).unwrap();
    assert_eq!(
        call(&db, "shopping_items_list", json!({})).unwrap()["total"],
        0
    );
    assert!(call(&db, "shopping_items_delete", json!({"id": item["id"]})).is_err());
}

#[test]
fn report_splits_shared_expenses_by_income() {
    let db = db();
    call(
        &db,
        "income_sources_create",
        json!({"name": "Salary", "person": "ana", "amount": 6000.0}),
    )
    .unwrap();
    call(
        &db,
        "income_sources_create",
        json!({"name": "Salary", "person": "bob", "amount": 4000.0}),
    )
    .unwrap();
    expense(&db, 1000.0, "rent", "ana", "2026-12-05");
    call(
        &db,
        "expenses_create",
        json!({"amount": 50.0, "description": "gift", "category": "personal", "person": "bob", "date": "2026-12-06", "shared": false}),
    )
    .unwrap();
    let r = call(&db, "report", json!({"month": "2026-12"})).unwrap();
    assert_eq!(r["total"], 1050.0);
    assert_eq!(r["shared_total"], 1000.0);
    let split = r["split"].as_array().unwrap();
    let ana = split.iter().find(|s| s["person"] == "ana").unwrap();
    let bob = split.iter().find(|s| s["person"] == "bob").unwrap();
    assert_eq!(ana["share"], 0.6);
    assert_eq!(ana["should_pay"], 600.0);
    assert_eq!(ana["balance"], 400.0);
    assert_eq!(bob["should_pay"], 400.0);
    assert_eq!(bob["balance"], -400.0);
}

#[test]
fn report_categories_cover_bills_and_card_purchases_too() {
    let db = db();
    expense(&db, 100.0, "food", "ana", "2026-12-05");
    call(
        &db,
        "bills_create",
        json!({"description": "Power", "amount": 200.0, "category": "home", "due_date": "2026-12-20"}),
    )
    .unwrap();
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Visa", "closing_day": 1, "due_day": 10}),
    )
    .unwrap();
    call(
        &db,
        "card_charges_create",
        json!({"card_id": card["id"], "description": "Shoes", "amount": 300.0, "category": "clothes", "date": "2026-12-03"}),
    )
    .unwrap();
    let r = call(&db, "report", json!({"month": "2026-12"})).unwrap();
    let cats: Vec<&str> = r["by_category"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["category"].as_str().unwrap())
        .collect();
    assert_eq!(
        cats,
        ["clothes", "home", "food"],
        "every expense, biggest first"
    );
    assert_eq!(r["total"], 600.0);
}

#[test]
fn every_tool_is_dispatchable_and_unknown_is_rejected() {
    let db = db();
    for t in specs() {
        let err = call(&db, t.name, json!({})).err().unwrap_or_default();
        assert!(!err.starts_with("unknown tool"), "{}: {err}", t.name);
        assert_eq!(t.schema["type"], "object", "{}", t.name);
    }
    assert!(
        call(&db, "nope", json!({}))
            .unwrap_err()
            .starts_with("unknown tool")
    );
}

#[test]
fn every_call_is_logged_with_outcome_and_duration() {
    let (_guard, logs) = crate::logging::capture::start();
    let db = db();
    call(&db, "shopping_items_create", json!({"item": "coffee"})).unwrap();
    call(&db, "expenses_list", json!({"fields": "secret"})).unwrap_err();

    let events = logs.events("tool call");
    assert_eq!(events.len(), 2);
    let ok = &events[0];
    assert_eq!(ok["tool"], "shopping_items_create");
    assert_eq!(ok["outcome"], "ok");
    assert!(ok["args"].as_str().unwrap().contains("coffee"));
    assert!(ok["ms"].is_number());
    let err = &events[1];
    assert_eq!(err["outcome"], "error");
    assert!(err["error"].as_str().unwrap().contains("secret"));
    assert_eq!(events[1]["level"], "WARN");
}

#[test]
fn guide_mentions_every_tool() {
    for t in specs() {
        assert!(GUIDE.contains(t.name), "GUIDE does not mention {}", t.name);
    }
}

#[test]
fn items_go_to_the_latest_open_list_or_start_a_new_one() {
    let db = db();
    let first = call(&db, "shopping_items_create", json!({"item": "coffee"})).unwrap();
    let lists = call(&db, "shopping_lists_list", json!({})).unwrap();
    assert_eq!(lists["total"], 1, "a list is started when none is open");
    assert_eq!(first["list_id"], lists["data"][0]["id"]);

    let newer = call(
        &db,
        "shopping_lists_create",
        json!({"name": "Assai", "date": "2099-01-01"}),
    )
    .unwrap();
    assert_eq!(newer["done"], false);
    let second = call(&db, "shopping_items_create", json!({"item": "rice"})).unwrap();
    assert_eq!(second["list_id"], newer["id"], "the newest open list wins");

    call(
        &db,
        "shopping_lists_update",
        json!({"id": newer["id"], "set": {"done": true}}),
    )
    .unwrap();
    let third = call(&db, "shopping_items_create", json!({"item": "beans"})).unwrap();
    assert_eq!(
        third["list_id"], first["list_id"],
        "done lists take no new items"
    );

    let explicit = call(
        &db,
        "shopping_items_create",
        json!({"item": "soap", "list_id": newer["id"], "qty": "2", "price": 3.5}),
    )
    .unwrap();
    assert_eq!(explicit["list_id"], newer["id"]);
    assert_eq!(explicit["price"], 3.5);
    assert!(
        call(
            &db,
            "shopping_items_create",
            json!({"item": "x", "list_id": 999})
        )
        .is_err(),
        "unknown lists are refused"
    );
}

#[test]
fn lists_summarise_their_items() {
    let db = db();
    let list = call(&db, "shopping_lists_create", json!({"date": "2026-12-05"})).unwrap();
    let id = list["id"].clone();
    for (item, status, price) in [
        ("coffee", "bought", Some(12.9)),
        ("milk", "bought", Some(5.1)),
        ("rice", "pending", None),
        ("candy", "ignored", None),
    ] {
        let i = call(
            &db,
            "shopping_items_create",
            json!({"item": item, "list_id": id, "price": price}),
        )
        .unwrap();
        call(
            &db,
            "shopping_items_update",
            json!({"id": i["id"], "set": {"status": status}}),
        )
        .unwrap();
    }
    let got = call(&db, "shopping_lists_list", json!({"id": id})).unwrap();
    assert_eq!(got["total"], 1);
    let l = &got["data"][0];
    assert_eq!(l["items"], 3, "ignored items do not count");
    assert_eq!(l["bought"], 2);
    assert_eq!(l["total"], 18.0);
    assert_eq!(l["date"], "2026-12-05");

    let pending = call(
        &db,
        "shopping_items_list",
        json!({"list_id": id, "status": "pending"}),
    )
    .unwrap();
    assert_eq!(pending["data"][0]["item"], "rice");
    assert!(
        call(
            &db,
            "shopping_items_update",
            json!({"id": pending["data"][0]["id"], "set": {"status": "lost"}})
        )
        .is_err(),
        "unknown statuses are refused"
    );

    call(&db, "shopping_lists_delete", json!({"id": id})).unwrap();
    assert_eq!(
        call(&db, "shopping_items_list", json!({})).unwrap()["total"],
        0,
        "deleting a list deletes its items"
    );
}

#[test]
fn lists_sort_newest_first() {
    let db = db();
    call(&db, "shopping_lists_create", json!({"date": "2026-11-01"})).unwrap();
    call(&db, "shopping_lists_create", json!({"date": "2026-12-01"})).unwrap();
    let lists = call(&db, "shopping_lists_list", json!({})).unwrap();
    assert_eq!(lists["data"][0]["date"], "2026-12-01");
}

fn months_ago(n: u32) -> String {
    let today = chrono::Local::now().date_naive();
    today
        .checked_sub_months(chrono::Months::new(n))
        .unwrap()
        .format("%Y-%m-%d")
        .to_string()
}

fn charge(
    db: &Db,
    card: &Value,
    description: &str,
    amount: f64,
    n: Option<i64>,
    date: &str,
) -> Value {
    call(
        db,
        "card_charges_create",
        json!({"card_id": card["id"], "description": description, "amount": amount, "installments": n, "date": date}),
    )
    .unwrap()
}

#[test]
fn card_state_follows_installments() {
    let db = db();
    // Closing on day 1 puts every purchase on the next month's bill, so the test does not
    // depend on today. "This bill" is the one due this month, as on the home page.
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Nubank", "last4": "1234", "closing_day": 1, "due_day": 8, "credit_limit": 5000.0}),
    )
    .unwrap();
    let tv = charge(&db, &card, "TV", 1000.0, Some(10), &months_ago(2));
    assert_eq!(
        tv["installment"], 2,
        "first bill last month: second installment now"
    );
    assert_eq!(tv["installment_amount"], 100.0);
    charge(&db, &card, "Old", 300.0, Some(3), &months_ago(12));
    charge(&db, &card, "Lunch", 50.0, None, &months_ago(0));

    let card = &call(&db, "cards_list", json!({"id": card["id"]})).unwrap()["data"][0];
    assert_eq!(
        card["bill"], 100.0,
        "this bill: a TV installment; lunch is on the next one"
    );
    assert_eq!(card["used"], 950.0, "nine TV installments left plus lunch");
    assert_eq!(card["available"], 4050.0);
}

#[test]
fn installment_remainder_goes_to_the_first_bill() {
    let db = db();
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Inter", "closing_day": 2}),
    )
    .unwrap();
    let first = format!("{}-01", &months_ago(0)[..7]);
    charge(&db, &card, "Shoes", 100.0, Some(3), &first);
    let card = &call(&db, "cards_list", json!({"id": card["id"]})).unwrap()["data"][0];
    assert_eq!(card["bill"], 33.34);
    assert_eq!(card["used"], 100.0);
}

#[test]
fn cards_reject_bad_last4_and_installments() {
    let db = db();
    assert!(call(&db, "cards_create", json!({"name": "X", "last4": "12a4"})).is_err());
    assert!(call(&db, "cards_create", json!({"name": "X", "closing_day": 32})).is_err());
    let card = call(&db, "cards_create", json!({"name": "X"})).unwrap();
    assert!(
        call(
            &db,
            "card_charges_create",
            json!({"card_id": card["id"], "description": "x", "amount": 1.0, "installments": 0}),
        )
        .is_err()
    );
}

#[test]
fn balance_counts_received_income_and_deposits_minus_spending() {
    let db = db();
    let salary = call(
        &db,
        "income_sources_create",
        json!({"name": "Salary", "person": "Ana", "amount": 1000.0, "pay_day": 1}),
    )
    .unwrap();
    call(
        &db,
        "incomes_receive",
        json!({"id": salary["id"], "month": &months_ago(0)[..7], "paid": true}),
    )
    .unwrap();
    call(
        &db,
        "income_sources_create",
        json!({"name": "Rent", "amount": 500.0, "pay_day": 31}),
    )
    .unwrap();
    call(
        &db,
        "deposits_create",
        json!({"description": "freelance", "amount": 200.0}),
    )
    .unwrap();
    call(
        &db,
        "deposits_create",
        json!({"description": "old", "amount": 999.0, "date": months_ago(1)}),
    )
    .unwrap();
    expense(&db, 300.0, "market", "Ana", &months_ago(0));
    for (amount, paid) in [(50.0, true), (70.0, false)] {
        let bill = call(
            &db,
            "bills_create",
            json!({"description": "bill", "amount": amount, "due_date": months_ago(0)}),
        )
        .unwrap();
        call(
            &db,
            "bills_update",
            json!({"id": bill["id"], "set": {"paid": paid}}),
        )
        .unwrap();
    }

    let b = call(&db, "balance", json!({})).unwrap();
    let received = b["income_received"].as_f64().unwrap();
    assert_eq!(received, 1000.0, "only the income marked received");
    assert_eq!(b["to_receive"], 500.0);
    assert_eq!(b["deposits"], 200.0, "only this month's money in");
    assert_eq!(
        b["spent"], 350.0,
        "paid bills are spent too, open ones not yet"
    );
    assert_eq!(b["balance"].as_f64().unwrap(), received + 200.0 - 350.0);
}

#[test]
fn income_sources_reject_bad_pay_day() {
    let db = db();
    assert!(
        call(
            &db,
            "income_sources_create",
            json!({"name": "x", "pay_day": 0})
        )
        .is_err()
    );
}

fn this_month() -> String {
    months_ago(0)[..7].to_string()
}

#[test]
fn fixed_bill_payments_are_per_month() {
    let db = db();
    let net = call(
        &db,
        "fixed_bills_create",
        json!({"name": "Internet", "amount": 120.0, "due_day": 10, "method": "pix"}),
    )
    .unwrap();
    let paid = |month: &str| {
        call(&db, "fixed_bills_list", json!({"month": month})).unwrap()["data"][0]["paid"].clone()
    };
    assert_eq!(paid("2001-01"), false);
    call(
        &db,
        "fixed_bills_pay",
        json!({"id": net["id"], "month": "2001-01", "paid": true}),
    )
    .unwrap();
    assert_eq!(paid("2001-01"), true);
    assert_eq!(paid("2001-02"), false, "each month is paid on its own");
    assert_eq!(
        call(&db, "fixed_bills_list", json!({})).unwrap()["data"][0]["paid"],
        false,
        "defaults to the current month"
    );
    call(
        &db,
        "fixed_bills_pay",
        json!({"id": net["id"], "month": "2001-01", "paid": false}),
    )
    .unwrap();
    assert_eq!(paid("2001-01"), false);
    assert!(
        call(
            &db,
            "fixed_bills_pay",
            json!({"id": net["id"], "month": "Jan", "paid": true})
        )
        .is_err()
    );
}

#[test]
fn a_paid_fixed_bill_keeps_what_was_paid_and_when() {
    let db = db();
    let net = call(
        &db,
        "fixed_bills_create",
        json!({"name": "Internet", "amount": 120.0, "due_day": 25}),
    )
    .unwrap();
    let now = &months_ago(0)[..7];
    for month in ["2001-01", now] {
        call(
            &db,
            "fixed_bills_pay",
            json!({"id": net["id"], "month": month, "paid": true}),
        )
        .unwrap();
    }
    call(
        &db,
        "fixed_bills_update",
        json!({"id": net["id"], "set": {"amount": 150.0}}),
    )
    .unwrap();
    let row = &call(&db, "fixed_bills_list", json!({})).unwrap()["data"][0];
    assert_eq!(row["amount"], 150.0);
    assert_eq!(
        row["paid_amount"], 120.0,
        "the payment keeps its own amount"
    );
    let dates: Vec<String> =
        call(&db, "transactions_list", json!({"sort": "date"})).unwrap()["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["date"].as_str().unwrap().to_string())
            .collect();
    assert_eq!(
        dates,
        ["2001-01-25".to_string(), months_ago(0)],
        "a past month is dated on its due day, this month on the day it was paid"
    );
}

#[test]
fn paying_the_current_card_bill_frees_its_limit() {
    let db = db();
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Visa", "closing_day": 2, "due_day": 10, "credit_limit": 1000.0}),
    )
    .unwrap();
    // Bought on the 1st, before closing on the 2nd: this month's bill, the one home shows to
    // pay, even after it closed.
    let month = chrono::Local::now().format("%Y-%m").to_string();
    call(
        &db,
        "card_charges_create",
        json!({"card_id": card["id"], "description": "TV", "amount": 300.0, "installments": 3, "date": format!("{month}-01")}),
    )
    .unwrap();
    let row = || call(&db, "cards_list", json!({})).unwrap()["data"][0].clone();
    assert_eq!(row()["bill"], 100.0, "this month's bill");
    assert_eq!(row()["used"], 300.0);
    let home = call(&db, "overview", json!({})).unwrap();
    assert_eq!(
        home["cards"][0]["bill"], 100.0,
        "home agrees with the card page"
    );
    call(
        &db,
        "cards_pay",
        json!({"id": card["id"], "month": month, "paid": true}),
    )
    .unwrap();
    assert_eq!(
        row()["used"],
        200.0,
        "the paid bill no longer holds the limit"
    );
    assert_eq!(row()["available"], 800.0);
}

#[test]
fn empty_creates_use_the_defaults() {
    let db = db();
    assert!(call(&db, "shopping_lists_create", json!({})).is_ok());
}

#[test]
fn a_pot_cannot_go_below_zero() {
    let db = db();
    let pot = call(&db, "pots_create", json!({"name": "trip"})).unwrap();
    call(
        &db,
        "pots_move",
        json!({"pot_id": pot["id"], "amount": 50.0}),
    )
    .unwrap();
    assert!(
        call(
            &db,
            "pots_move",
            json!({"pot_id": pot["id"], "amount": -80.0})
        )
        .is_err()
    );
    assert!(
        call(
            &db,
            "pots_move",
            json!({"pot_id": pot["id"], "amount": -50.0})
        )
        .is_ok()
    );
}

#[test]
fn deleting_a_fixed_bill_keeps_what_was_already_paid() {
    let db = db();
    let net = call(
        &db,
        "fixed_bills_create",
        json!({"name": "Internet", "amount": 120.0, "due_day": 10}),
    )
    .unwrap();
    call(
        &db,
        "fixed_bills_pay",
        json!({"id": net["id"], "month": "2001-01", "paid": true}),
    )
    .unwrap();
    call(&db, "fixed_bills_delete", json!({"id": net["id"]})).unwrap();
    let left = call(&db, "transactions_list", json!({})).unwrap();
    assert_eq!(left["total"], 1, "the payment stays in the history");
    assert_eq!(left["data"][0]["amount"], 120.0);
}

#[test]
fn transactions_create_takes_a_type() {
    let db = db();
    let t = call(
        &db,
        "transactions_create",
        json!({"description": "gift", "amount": 50.0, "type": "income"}),
    )
    .unwrap();
    assert_eq!(t["type"], "income", "{t}");
    assert_eq!(t["kind"], "income", "{t}");
    let t = call(
        &db,
        "transactions_create",
        json!({"description": "pharmacy", "amount": 5.0, "type": "one_off"}),
    )
    .unwrap();
    assert_eq!(t["type"], "one_off", "{t}");
    assert!(
        call(
            &db,
            "transactions_create",
            json!({"amount": 1.0, "type": "saving"})
        )
        .is_err()
    );
}

#[test]
fn ledger_sorts_paid_bills_last() {
    let db = db();
    let bill = call(
        &db,
        "bills_create",
        json!({"description": "water", "due_date": "2026-12-20"}),
    )
    .unwrap();
    call(
        &db,
        "bills_update",
        json!({"id": bill["id"], "set": {"paid": true}}),
    )
    .unwrap();
    expense(&db, 10.0, "food", "ana", "2026-12-01");
    let pot = call(&db, "pots_create", json!({"name": "trip"})).unwrap();
    call(
        &db,
        "pots_move",
        json!({"pot_id": pot["id"], "amount": 5.0, "date": "2026-12-02"}),
    )
    .unwrap();
    let order: Vec<String> = call(&db, "transactions_list", json!({"sort": "done,-date"})).unwrap()
        ["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["description"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(order.last().unwrap(), "water", "{order:?}");
}

#[test]
fn every_dated_list_filters_by_month() {
    let db = db();
    for date in ["2026-11-03", "2026-12-01"] {
        call(&db, "shopping_lists_create", json!({"date": date})).unwrap();
        call(
            &db,
            "deposits_create",
            json!({"description": "x", "amount": 1.0, "date": date}),
        )
        .unwrap();
        call(
            &db,
            "bills_create",
            json!({"description": "x", "due_date": date}),
        )
        .unwrap();
    }
    let card = call(&db, "cards_create", json!({"name": "Nu"})).unwrap();
    charge(&db, &card, "x", 1.0, None, "2026-11-03");
    for tool in [
        "shopping_lists_list",
        "deposits_list",
        "bills_list",
        "card_charges_list",
    ] {
        assert_eq!(
            call(&db, tool, json!({"month": "2026-11"})).unwrap()["total"],
            1,
            "{tool}"
        );
    }
    call(&db, "wishes_create", json!({"item": "TV"})).unwrap();
    assert_eq!(
        call(&db, "wishes_list", json!({"month": this_month()})).unwrap()["total"],
        1
    );
}

#[test]
fn incomes_count_as_received_only_once_marked() {
    let db = db();
    let rent = call(
        &db,
        "income_sources_create",
        json!({"name": "Rent", "amount": 500.0, "pay_day": 1}),
    )
    .unwrap();
    let balance = |m: &str| call(&db, "balance", json!({"month": m})).unwrap();
    let paid = |m: &str| {
        call(&db, "income_sources_list", json!({"month": m})).unwrap()["data"][0]["paid"].clone()
    };
    assert_eq!(
        balance("2001-01")["income_received"],
        0.0,
        "a past month too"
    );
    assert_eq!(balance("2001-01")["to_receive"], 500.0);
    call(
        &db,
        "incomes_receive",
        json!({"id": rent["id"], "month": "2001-01", "paid": true}),
    )
    .unwrap();
    assert_eq!(balance("2001-01")["income_received"], 500.0);
    assert_eq!(balance("2001-01")["to_receive"], 0.0);
    assert_eq!(
        balance("2001-01")["deposits"],
        0.0,
        "a received income is not a deposit"
    );
    assert_eq!(paid("2001-01"), true);
    assert_eq!(paid("2001-02"), false, "marked month by month");
    assert_eq!(call(&db, "deposits_list", json!({})).unwrap()["total"], 0);
    call(
        &db,
        "incomes_receive",
        json!({"id": rent["id"], "month": "2001-01", "paid": false}),
    )
    .unwrap();
    assert_eq!(balance("2001-01")["income_received"], 0.0);
}

#[test]
fn purchases_and_deposits_need_an_amount() {
    let db = db();
    let card = call(&db, "cards_create", json!({"name": "Visa"})).unwrap();
    for (tool, args) in [
        (
            "card_charges_create",
            json!({"card_id": card["id"], "description": "x", "amount": 0.0}),
        ),
        (
            "card_charges_create",
            json!({"card_id": card["id"], "description": "x"}),
        ),
        (
            "deposits_create",
            json!({"description": "x", "amount": 0.0}),
        ),
    ] {
        assert!(call(&db, tool, args.clone()).is_err(), "{tool} {args}");
    }
    assert_eq!(
        call(&db, "card_charges_list", json!({})).unwrap()["total"],
        0
    );
}

#[test]
fn a_bill_made_one_off_and_back_keeps_its_due_date() {
    let db = db();
    let t = call(
        &db,
        "bills_create",
        json!({"description": "Water", "amount": 80.0, "due_date": "2026-12-25"}),
    )
    .unwrap();
    let set = |ty: &str| {
        call(
            &db,
            "transactions_update",
            json!({"id": t["id"], "set": {"type": ty}}),
        )
        .unwrap()
    };
    assert_eq!(set("one_off")["due_date"], Value::Null);
    assert_eq!(set("bill")["due_date"], "2026-12-25");
}

#[test]
fn a_future_purchase_names_its_first_bill() {
    let db = db();
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Visa", "closing_day": 2}),
    )
    .unwrap();
    for date in ["2099-03-01", "2099-03-05"] {
        charge(&db, &card, date, 100.0, Some(2), date);
    }
    let rows = call(&db, "card_charges_list", json!({"sort": "date"})).unwrap();
    assert_eq!(
        rows["data"][0]["first_bill"], "2099-03",
        "before closing: that month's bill"
    );
    assert_eq!(
        rows["data"][1]["first_bill"], "2099-04",
        "after closing: the next one"
    );
}

#[test]
fn bills_list_unpaid_first_by_due_date() {
    let db = db();
    for (d, due, paid) in [
        ("water", "2026-12-20", false),
        ("power", "2026-12-10", true),
        ("gas", "2026-12-15", false),
    ] {
        let b = call(
            &db,
            "bills_create",
            json!({"description": d, "amount": 50.0, "due_date": due}),
        )
        .unwrap();
        call(
            &db,
            "bills_update",
            json!({"id": b["id"], "set": {"paid": paid}}),
        )
        .unwrap();
    }
    let page = call(&db, "bills_list", json!({})).unwrap();
    let order: Vec<&str> = page["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["description"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["gas", "water", "power"]);
    assert_eq!(
        call(&db, "bills_list", json!({"paid": false})).unwrap()["total"],
        2
    );
}

#[test]
fn wishes_keep_item_link_and_price() {
    let db = db();
    let w = call(
        &db,
        "wishes_create",
        json!({"item": "TV", "link": "https://example.com/tv", "price": 3299.9}),
    )
    .unwrap();
    assert_eq!(w["price"], 3299.9);
    assert_eq!(w["bought"], false);
}

#[test]
fn overview_sums_the_month_and_lists_the_agenda() {
    let db = db();
    let m = "2020-03";
    let salary = call(
        &db,
        "income_sources_create",
        json!({"name": "Salary", "amount": 1000.0, "pay_day": 5}),
    )
    .unwrap();
    call(
        &db,
        "incomes_receive",
        json!({"id": salary["id"], "month": m, "paid": true}),
    )
    .unwrap();
    call(
        &db,
        "deposits_create",
        json!({"description": "freelance", "amount": 200.0, "date": "2020-03-10"}),
    )
    .unwrap();
    call(
        &db,
        "deposits_create",
        json!({"description": "other month", "amount": 999.0, "date": "2020-04-10"}),
    )
    .unwrap();
    expense(&db, 300.0, "market", "Ana", "2020-03-02");
    call(
        &db,
        "bills_create",
        json!({"description": "Water", "amount": 100.0, "due_date": "2020-03-12"}),
    )
    .unwrap();
    let light = call(
        &db,
        "bills_create",
        json!({"description": "Light", "amount": 50.0, "due_date": "2020-03-20"}),
    )
    .unwrap();
    call(
        &db,
        "bills_update",
        json!({"id": light["id"], "set": {"paid": true}}),
    )
    .unwrap();
    let net = call(
        &db,
        "fixed_bills_create",
        json!({"name": "Internet", "amount": 120.0, "due_day": 10}),
    )
    .unwrap();
    call(
        &db,
        "fixed_bills_pay",
        json!({"id": net["id"], "month": m, "paid": true}),
    )
    .unwrap();
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Nubank", "closing_day": 28, "due_day": 5, "credit_limit": 1000.0}),
    )
    .unwrap();
    charge(&db, &card, "tv", 600.0, Some(3), "2020-02-10");

    let o = call(&db, "overview", json!({"month": m})).unwrap();
    assert_eq!(o["month"], m);
    assert_eq!(
        o["income"]["money_in"], 1200.0,
        "incomes plus this month's deposits"
    );
    assert_eq!(o["out"]["cards"], 200.0, "second installment of the tv");
    assert_eq!(o["out"]["bills"], 150.0);
    assert_eq!(o["out"]["fixed"], 120.0);
    assert_eq!(o["out"]["spend"], 300.0);
    assert_eq!(o["out"]["total"], 770.0);
    assert_eq!(
        o["paid_out"],
        300.0 + 50.0 + 120.0,
        "spending plus paid bills"
    );
    assert_eq!(o["spare"], 430.0);

    let agenda = o["agenda"].as_array().unwrap();
    let status = |name: &str| agenda.iter().find(|a| a["name"] == name).unwrap()["status"].clone();
    assert_eq!(status("Water"), "late", "unpaid after its due date");
    assert_eq!(status("Light"), "paid");
    assert_eq!(status("Internet"), "paid");
    assert_eq!(status("Salary"), "received");
    let days: Vec<i64> = agenda.iter().map(|a| a["day"].as_i64().unwrap()).collect();
    assert!(days.is_sorted(), "agenda in day order: {days:?}");

    let history = o["history"].as_array().unwrap();
    assert_eq!(history.len(), 6);
    assert_eq!(history[0]["month"], "2019-10");
    assert_eq!(history[5]["month"], m);
    assert_eq!(history[5]["money_out"], 770.0);
    assert_eq!(o["cards"][0]["bill"], 200.0);
    assert!(call(&db, "overview", json!({"month": "2020-13"})).is_err());
}

#[test]
fn every_entry_lives_in_one_ledger_with_its_type() {
    let db = db();
    expense(&db, 30.0, "lunch", "ana", "2026-12-01");
    let bill = call(
        &db,
        "bills_create",
        json!({"description": "Water", "amount": 90.0, "due_date": "2026-12-20"}),
    )
    .unwrap();
    call(
        &db,
        "deposits_create",
        json!({"description": "freelance", "amount": 500.0, "date": "2026-12-03"}),
    )
    .unwrap();
    let card = call(&db, "cards_create", json!({"name": "Nubank"})).unwrap();
    charge(&db, &card, "tv", 900.0, Some(3), "2026-12-04");
    let net = call(
        &db,
        "fixed_bills_create",
        json!({"name": "Internet", "amount": 120.0, "due_day": 10}),
    )
    .unwrap();
    call(
        &db,
        "fixed_bills_pay",
        json!({"id": net["id"], "month": "2026-12", "paid": true}),
    )
    .unwrap();

    let all = call(
        &db,
        "transactions_list",
        json!({"month": "2026-12", "per_page": 100}),
    )
    .unwrap();
    assert_eq!(all["total"], 5, "{all}");
    let ty = |d: &str| {
        all["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["description"] == d)
            .unwrap()["type"]
            .clone()
    };
    assert_eq!(ty("lunch"), "one_off");
    assert_eq!(ty("Water"), "bill");
    assert_eq!(ty("freelance"), "income");
    assert_eq!(ty("tv"), "installments");
    assert_eq!(ty("Internet"), "fixed");

    let bills = call(&db, "transactions_list", json!({"type": "bill"})).unwrap();
    assert_eq!(bills["total"], 1);
    assert_eq!(
        call(&db, "expenses_list", json!({})).unwrap()["total"],
        1,
        "a bill is not a plain expense"
    );
    let paid = call(
        &db,
        "bills_update",
        json!({"id": bill["id"], "set": {"paid": true}}),
    )
    .unwrap();
    assert_eq!(paid["paid"], true);
    assert_eq!(
        call(&db, "bills_list", json!({"paid": true})).unwrap()["total"],
        1
    );
    call(
        &db,
        "fixed_bills_pay",
        json!({"id": net["id"], "month": "2026-12", "paid": false}),
    )
    .unwrap();
    assert_eq!(
        call(&db, "transactions_list", json!({"type": "fixed"})).unwrap()["total"],
        0
    );
}

#[test]
fn the_piggy_bank_keeps_savings_out_of_the_month() {
    let db = db();
    let m = this_month();
    call(
        &db,
        "income_sources_create",
        json!({"name": "Salary", "amount": 1000.0, "pay_day": 1}),
    )
    .unwrap();
    let pot = call(
        &db,
        "pots_create",
        json!({"name": "Cofrinho", "target": 5000.0}),
    )
    .unwrap();
    call(
        &db,
        "pots_move",
        json!({"pot_id": pot["id"], "amount": 300.0}),
    )
    .unwrap();
    call(
        &db,
        "pots_move",
        json!({"pot_id": pot["id"], "amount": -100.0, "description": "pizza"}),
    )
    .unwrap();
    let pots = call(&db, "pots_list", json!({})).unwrap();
    assert_eq!(pots["data"][0]["balance"], 200.0);
    assert_eq!(pots["data"][0]["target"], 5000.0);
    let o = call(&db, "overview", json!({"month": m})).unwrap();
    assert_eq!(o["out"]["savings"], 200.0, "net saved this month");
    assert_eq!(
        o["spare"], 800.0,
        "saving is not spending but leaves the month"
    );
    assert_eq!(o["out"]["spend"], 0.0);
    assert_eq!(o["pots"][0]["balance"], 200.0);
    assert!(
        call(
            &db,
            "pots_move",
            json!({"pot_id": pot["id"], "amount": 0.0})
        )
        .is_err()
    );
}

#[test]
fn card_bills_are_paid_per_month() {
    let db = db();
    let card = call(
        &db,
        "cards_create",
        json!({"name": "Nubank", "closing_day": 28, "due_day": 5}),
    )
    .unwrap();
    charge(&db, &card, "tv", 300.0, Some(3), "2020-02-10");
    call(
        &db,
        "cards_pay",
        json!({"id": card["id"], "month": "2020-03", "paid": true}),
    )
    .unwrap();
    let o = call(&db, "overview", json!({"month": "2020-04"})).unwrap();
    let status = |o: &Value| {
        o["agenda"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["kind"] == "card")
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(status(&o), "late", "april bill never paid");
    let o = call(&db, "overview", json!({"month": "2020-03"})).unwrap();
    assert_eq!(status(&o), "paid");
}

#[test]
fn a_ledger_entry_can_change_its_type() {
    let db = db();
    let t = call(
        &db,
        "transactions_create",
        json!({"description": "Gas", "amount": 80.0, "date": "2026-12-03"}),
    )
    .unwrap();
    assert_eq!(t["type"], "one_off");
    let set = |ty: &str| {
        call(
            &db,
            "transactions_update",
            json!({"id": t["id"], "set": {"type": ty}}),
        )
    };
    let b = set("bill").unwrap();
    assert_eq!(b["type"], "bill");
    assert_eq!(b["due_date"], "2026-12-03", "a bill needs a due date");
    let i = set("income").unwrap();
    assert_eq!(i["type"], "income");
    assert_eq!(i["due_date"], Value::Null);
    assert_eq!(set("one_off").unwrap()["type"], "one_off");
    assert!(set("card").is_err(), "card entries come from a card");
    let card = call(&db, "cards_create", json!({"name": "Nubank"})).unwrap();
    let ch = charge(&db, &card, "tv", 300.0, Some(3), "2026-12-04");
    assert!(
        call(
            &db,
            "transactions_update",
            json!({"id": ch["id"], "set": {"type": "bill"}})
        )
        .is_err()
    );
}
