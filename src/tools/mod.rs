//! Application layer: the single operation registry. The HTTP API, the MCP server and the
//! agent all go through `specs()` and `call()`, so inputs and outputs are identical everywhere.

use crate::domain::*;
use crate::store::{
    self, BILLS, CARD_CHARGES, CARDS, DEPOSITS, Db, EXPENSES, FIXED_BILLS, INCOME_SOURCES, POTS,
    SHOPPING_ITEMS, SHOPPING_LISTS, TRANSACTIONS, WISHES,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Instant;
use tracing::{info, warn};

#[cfg(test)]
mod tests;

/// How to use these tools well. Sent as MCP server instructions and embedded in the
/// WhatsApp agent's system prompt, so every client follows the same rules.
pub const GUIDE: &str = "Chatice manages a couple's household finances: expenses, shopping lists, monthly incomes, how shared bills split in proportion to income, and the piggy bank (cofrinho).

Reading data:
- expenses_list, shopping_lists_list, shopping_items_list, cards_list, card_charges_list, income_sources_list, deposits_list, bills_list, fixed_bills_list, wishes_list, transactions_list and pots_list share one query model: search (text), fields (comma-separated), page, per_page (max 100), sort (prefix '-' for descending) plus filters (month YYYY-MM, person, category; done and id for lists; list_id and status for items). Responses are {data, page, per_page, total}.
- Shopping is two tables: shopping lists (date, optional name, done, with items/bought counts and the bought total) and the items of each list (item, qty, status pending/bought/ignored, price). What is missing at home = shopping_items_list with status=pending.
- transactions_list is the whole ledger: every expense, bill, card purchase, paid fixed bill, one-off income and piggy-bank move, each with a type (one_off, bill, fixed, card, installments, income, saving); filter with type=... and month. expenses, bills, deposits and card_charges are views of it for creating and fixing entries; transactions_create / transactions_update / transactions_delete work on any entry.
- report gives a month's totals by category and the income-proportional split of shared expenses (should_pay, paid, balance per person).

Changing data:
- expenses_create records an expense; amounts are in BRL (23.90, not cents). Expenses are shared by default; set shared=false only for clearly personal ones.
- shopping_items_create adds a missing item; it goes to the newest open list (a new list starts when none is open), so do not create lists for single items. shopping_lists_create starts a list only when asked (e.g. a trip to a store).
- When an item is bought, shopping_items_update with set={status: \"bought\"}, plus price when given (and record the expense with expenses_create). When it is no longer needed, set={status: \"ignored\"} instead of deleting it.
- When a shopping trip is finished, shopping_lists_update with set={done: true}.
- Credit cards: cards_list gives each card's current bill (bill), what is committed on the limit (used) and what is left (available). card_charges are purchases on a card: total amount, number of installments and date; installment says which installment the current bill holds (above installments = paid off). Record a purchase with card_charges_create using the total amount and the number of installments, never one charge per installment. Register a card with cards_create (name, last4, closing_day, due_day, credit_limit); fix mistakes with cards_update / cards_delete and card_charges_update / card_charges_delete after listing to find the id.
- Balance: income_sources are the monthly incomes (name, person, amount, pay_day); deposits are one-off money in (description, amount, date), e.g. a freelance payment or a gift. incomes count as money in only once marked received for the month with incomes_receive {id, month, paid: true}. balance gives the month's money in (incomes marked received + deposits), what is still to receive, the spending and the balance. Manage them with income_sources_create / income_sources_update / income_sources_delete and deposits_create / deposits_update / deposits_delete; list them with income_sources_list and deposits_list.
- Piggy bank (cofrinho): pots are savings boxes with an optional target; pots_list shows each balance. pots_move puts money in (positive amount) or takes it out (negative), e.g. the month's leftover. Saving is not spending, but it leaves the month's money. Create one with pots_create when asked; pots_update / pots_delete fix or remove one.
- Card bills: cards_pay marks (paid=true) or unmarks a card's bill of a month (YYYY-MM of the closing) as paid.
- overview gives one month at a glance: money in, what goes out (card bills, bills, fixed bills, spending), the expected spare money, the agenda of due days and paydays with their status, each card's bill and the last 6 months. Use it for questions like how the month is going.
- Bills (boletos) are one-off bills to pay this month (description, amount, due_date); mark them paid with bills_update set={paid: true}. Fixed bills are monthly bills paid outside a card, e.g. internet by pix (name, amount, due_day, method); fixed_bills_list gives paid for a month (default the current one; filter month=YYYY-MM), and fixed_bills_pay {id, month, paid: true} marks a month paid. Use bills_create / bills_delete / bills_list and fixed_bills_create / fixed_bills_update / fixed_bills_delete / fixed_bills_list. Every list with dates also filters by month=YYYY-MM.
- Wishes are things someone wants to buy (item, link, price seen): wishes_create, wishes_list, wishes_update (bought=true when bought), wishes_delete.
- incomes_set stores a person's net income for a month (replaces the previous value).
- To change or delete something (expenses_update, expenses_delete, shopping_items_update, shopping_items_delete, shopping_lists_update, shopping_lists_delete), list first to find its id. Never guess ids.
- Store names and descriptions exactly as the user wrote them; never translate data.
- Never invent numbers, items or ids: read them with the tools.";

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

fn schema<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap()
}

pub fn specs() -> Vec<ToolSpec> {
    macro_rules! t {
        ($name:literal, $desc:literal, $ty:ty) => {
            ToolSpec {
                name: $name,
                description: $desc,
                schema: schema::<$ty>(),
            }
        };
    }
    vec![
        t!(
            "expenses_list",
            "List expenses with search, filters, field selection and pagination.",
            ListQuery
        ),
        t!("expenses_create", "Record an expense.", NewExpense),
        t!(
            "expenses_update",
            "Change fields of an expense by id.",
            Update
        ),
        t!("expenses_delete", "Delete an expense by id.", Id),
        t!(
            "shopping_lists_list",
            "List shopping lists (newest first) with item counts and the bought total.",
            ListQuery
        ),
        t!(
            "shopping_lists_create",
            "Start a shopping list.",
            NewShoppingList
        ),
        t!(
            "shopping_lists_update",
            "Change a shopping list by id, e.g. set done=true when the trip is finished.",
            Update
        ),
        t!(
            "shopping_lists_delete",
            "Delete a shopping list and its items by id.",
            Id
        ),
        t!(
            "shopping_items_list",
            "List shopping items. Use status=pending for what is missing.",
            ListQuery
        ),
        t!(
            "shopping_items_create",
            "Add a missing item; it goes to the newest open shopping list.",
            NewShoppingItem
        ),
        t!(
            "shopping_items_update",
            "Change a shopping item by id: status pending/bought/ignored, price, qty, list_id.",
            Update
        ),
        t!("shopping_items_delete", "Remove a shopping item by id.", Id),
        t!(
            "cards_list",
            "List credit cards with the current bill, used limit and available limit.",
            ListQuery
        ),
        t!("cards_create", "Register a credit card.", NewCard),
        t!("cards_update", "Change a credit card by id.", Update),
        t!(
            "cards_delete",
            "Delete a credit card and its charges by id.",
            Id
        ),
        t!(
            "card_charges_list",
            "List purchases on cards (filter card_id) with the current installment.",
            ListQuery
        ),
        t!(
            "card_charges_create",
            "Record a card purchase: total amount and number of installments.",
            NewCardCharge
        ),
        t!(
            "card_charges_update",
            "Change a card purchase by id.",
            Update
        ),
        t!("card_charges_delete", "Delete a card purchase by id.", Id),
        t!(
            "income_sources_list",
            "List the monthly incomes with their pay day and paid (received) for a month (default this one; filter month=YYYY-MM).",
            ListQuery
        ),
        t!(
            "incomes_receive",
            "Mark (paid=true) or unmark a monthly income as received for a month (YYYY-MM).",
            FixedPayment
        ),
        t!(
            "income_sources_create",
            "Register a monthly income: name, person, amount and pay day.",
            NewIncomeSource
        ),
        t!(
            "income_sources_update",
            "Change a monthly income by id.",
            Update
        ),
        t!(
            "income_sources_delete",
            "Delete a monthly income by id.",
            Id
        ),
        t!(
            "deposits_list",
            "List one-off money in, newest first.",
            ListQuery
        ),
        t!(
            "deposits_create",
            "Record one-off money in (not a monthly income).",
            NewDeposit
        ),
        t!("deposits_update", "Change a deposit by id.", Update),
        t!("deposits_delete", "Delete a deposit by id.", Id),
        t!(
            "balance",
            "This month's balance: incomes already paid, deposits, still to receive, spending.",
            BalanceQuery
        ),
        t!(
            "overview",
            "One month at a glance (default this month): money in, cards/bills/fixed/spending out, spare, agenda of due days, cards, last 6 months.",
            BalanceQuery
        ),
        t!(
            "bills_list",
            "List bills (boletos), unpaid first by due date; filter paid, month.",
            ListQuery
        ),
        t!(
            "bills_create",
            "Add a bill to pay: description, amount, due date.",
            NewBill
        ),
        t!(
            "bills_update",
            "Change a bill by id, e.g. set paid=true.",
            Update
        ),
        t!("bills_delete", "Delete a bill by id.", Id),
        t!(
            "fixed_bills_list",
            "List monthly fixed bills paid outside a card, with whether this month is paid.",
            ListQuery
        ),
        t!(
            "fixed_bills_create",
            "Register a monthly fixed bill: name, amount, due day, payment method.",
            NewFixedBill
        ),
        t!("fixed_bills_update", "Change a fixed bill by id.", Update),
        t!(
            "fixed_bills_pay",
            "Mark (paid=true) or unmark a fixed bill as paid for a month (YYYY-MM).",
            FixedPayment
        ),
        t!("fixed_bills_delete", "Delete a fixed bill by id.", Id),
        t!(
            "wishes_list",
            "List the wish list: item, link, price seen, bought.",
            ListQuery
        ),
        t!("wishes_create", "Add something to the wish list.", NewWish),
        t!(
            "wishes_update",
            "Change a wish by id, e.g. set bought=true.",
            Update
        ),
        t!("wishes_delete", "Delete a wish by id.", Id),
        t!(
            "transactions_list",
            "List the ledger: every entry with its type (one_off, bill, fixed, card, installments, income, saving); filter type, month, person, category, card_id, paid.",
            ListQuery
        ),
        t!(
            "transactions_create",
            "Add an expense to the ledger; with a due_date it is a bill to pay.",
            NewTransaction
        ),
        t!(
            "transactions_update",
            "Change a ledger entry by id; set.type (one_off, bill, income) switches what it is.",
            Update
        ),
        t!("transactions_delete", "Delete a ledger entry by id.", Id),
        t!(
            "pots_list",
            "List piggy banks (cofrinhos) with balance and target.",
            ListQuery
        ),
        t!("pots_create", "Create a piggy bank (cofrinho).", NewPot),
        t!("pots_update", "Change a piggy bank by id.", Update),
        t!("pots_delete", "Delete a piggy bank and its moves.", Id),
        t!(
            "pots_move",
            "Put money in a piggy bank (positive amount) or take it out (negative).",
            PotMove
        ),
        t!(
            "cards_pay",
            "Mark (paid=true) or unmark a card's bill of a month (YYYY-MM) as paid.",
            FixedPayment
        ),
        t!(
            "report",
            "Monthly report: totals by category and person, and how shared expenses split by income.",
            ReportQuery
        ),
    ]
}

fn args<T: DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("invalid arguments: {e}"))
}

/// Purchases and money in only exist with an amount.
fn positive(amount: Option<f64>) -> Result<(), String> {
    match amount {
        Some(a) if a > 0.0 => Ok(()),
        _ => Err("amount must be greater than zero".into()),
    }
}

/// Runs a tool and logs it (name, args, outcome, duration). Every adapter goes through here.
pub fn call(db: &Db, name: &str, input: Value) -> Result<Value, String> {
    let start = Instant::now();
    let args = input.to_string();
    let result = dispatch(db, name, input);
    let ms = start.elapsed().as_millis() as u64;
    match &result {
        Ok(_) => info!(tool = name, %args, outcome = "ok", ms, "tool call"),
        Err(e) => warn!(tool = name, %args, outcome = "error", error = %e, ms, "tool call"),
    }
    result
}

fn dispatch(db: &Db, name: &str, input: Value) -> Result<Value, String> {
    let conn = db
        .lock()
        .map_err(|_| "database lock poisoned".to_string())?;
    let c = &*conn;
    match name {
        "expenses_list" => store::list(c, &EXPENSES, args(input)?),
        "expenses_create" => {
            let a: NewExpense = args(input)?;
            store::insert(
                c,
                &EXPENSES,
                &[
                    ("person", json!(a.person)),
                    ("amount", json!(a.amount)),
                    ("category", json!(a.category)),
                    ("description", json!(a.description)),
                    ("date", json!(a.date)),
                    ("shared", json!(a.shared)),
                ],
            )
        }
        "expenses_update" => store::update(c, &EXPENSES, args(input)?),
        "expenses_delete" => store::delete(c, &EXPENSES, args(input)?),
        "shopping_lists_list" => store::list(c, &SHOPPING_LISTS, args(input)?),
        "shopping_lists_create" => {
            let a: NewShoppingList = args(input)?;
            store::insert(
                c,
                &SHOPPING_LISTS,
                &[("name", json!(a.name)), ("date", json!(a.date))],
            )
        }
        "shopping_lists_update" => store::update(c, &SHOPPING_LISTS, args(input)?),
        "shopping_lists_delete" => store::delete(c, &SHOPPING_LISTS, args(input)?),
        "shopping_items_list" => store::list(c, &SHOPPING_ITEMS, args(input)?),
        "shopping_items_create" => store::add_item(c, args(input)?),
        "shopping_items_update" => store::update(c, &SHOPPING_ITEMS, args(input)?),
        "shopping_items_delete" => store::delete(c, &SHOPPING_ITEMS, args(input)?),
        "cards_list" => store::list(c, &CARDS, args(input)?),
        "cards_create" => {
            let a: NewCard = args(input)?;
            store::insert(
                c,
                &CARDS,
                &[
                    ("name", json!(a.name)),
                    ("last4", json!(a.last4)),
                    ("closing_day", json!(a.closing_day)),
                    ("due_day", json!(a.due_day)),
                    ("credit_limit", json!(a.credit_limit)),
                ],
            )
        }
        "cards_update" => store::update(c, &CARDS, args(input)?),
        "cards_delete" => store::delete(c, &CARDS, args(input)?),
        "card_charges_list" => store::list(c, &CARD_CHARGES, args(input)?),
        "card_charges_create" => {
            let a: NewCardCharge = args(input)?;
            positive(a.amount)?;
            store::insert(
                c,
                &CARD_CHARGES,
                &[
                    ("card_id", json!(a.card_id)),
                    ("description", json!(a.description)),
                    ("amount", json!(a.amount)),
                    ("installments", json!(a.installments)),
                    ("date", json!(a.date)),
                    ("category", json!(a.category)),
                ],
            )
        }
        "card_charges_update" => store::update(c, &CARD_CHARGES, args(input)?),
        "card_charges_delete" => store::delete(c, &CARD_CHARGES, args(input)?),
        "income_sources_list" => store::list_incomes(c, args(input)?),
        "incomes_receive" => store::pay_fixed(c, args(input)?),
        "income_sources_create" => {
            let a: NewIncomeSource = args(input)?;
            store::insert(
                c,
                &INCOME_SOURCES,
                &[
                    ("name", json!(a.name)),
                    ("person", json!(a.person)),
                    ("amount", json!(a.amount)),
                    ("pay_day", json!(a.pay_day)),
                ],
            )
        }
        "income_sources_update" => store::update(c, &INCOME_SOURCES, args(input)?),
        "income_sources_delete" => store::delete(c, &INCOME_SOURCES, args(input)?),
        "deposits_list" => store::list(c, &DEPOSITS, args(input)?),
        "deposits_create" => {
            let a: NewDeposit = args(input)?;
            positive(a.amount)?;
            store::insert(
                c,
                &DEPOSITS,
                &[
                    ("description", json!(a.description)),
                    ("amount", json!(a.amount)),
                    ("person", json!(a.person)),
                    ("date", json!(a.date)),
                ],
            )
        }
        "deposits_update" => store::update(c, &DEPOSITS, args(input)?),
        "deposits_delete" => store::delete(c, &DEPOSITS, args(input)?),
        "balance" => store::balance(c, args::<BalanceQuery>(input)?.month),
        "overview" => store::overview(c, args::<BalanceQuery>(input)?.month),
        "bills_list" => store::list(c, &BILLS, args(input)?),
        "bills_create" => {
            let a: NewBill = args(input)?;
            store::insert(
                c,
                &BILLS,
                &[
                    ("description", json!(a.description)),
                    ("amount", json!(a.amount)),
                    (
                        "due_date",
                        json!(a.due_date.unwrap_or_else(|| {
                            chrono::Local::now().format("%Y-%m-%d").to_string()
                        })),
                    ),
                    ("category", json!(a.category)),
                ],
            )
        }
        "bills_update" => store::update(c, &BILLS, args(input)?),
        "bills_delete" => store::delete(c, &BILLS, args(input)?),
        "fixed_bills_list" => store::list_fixed(c, args(input)?),
        "fixed_bills_pay" => store::pay_fixed(c, args(input)?),
        "fixed_bills_create" => {
            let a: NewFixedBill = args(input)?;
            store::insert(
                c,
                &FIXED_BILLS,
                &[
                    ("name", json!(a.name)),
                    ("amount", json!(a.amount)),
                    ("due_day", json!(a.due_day)),
                    ("method", json!(a.method)),
                ],
            )
        }
        "fixed_bills_update" => store::update(c, &FIXED_BILLS, args(input)?),
        "fixed_bills_delete" => store::delete(c, &FIXED_BILLS, args(input)?),
        "wishes_list" => store::list(c, &WISHES, args(input)?),
        "wishes_create" => {
            let a: NewWish = args(input)?;
            store::insert(
                c,
                &WISHES,
                &[
                    ("item", json!(a.item)),
                    ("link", json!(a.link)),
                    ("price", json!(a.price)),
                ],
            )
        }
        "wishes_update" => store::update(c, &WISHES, args(input)?),
        "wishes_delete" => store::delete(c, &WISHES, args(input)?),
        "transactions_list" => store::list(c, &TRANSACTIONS, args(input)?),
        "transactions_create" => {
            let a: NewTransaction = args(input)?;
            store::insert(
                c,
                &TRANSACTIONS,
                &[
                    ("description", json!(a.description)),
                    ("amount", json!(a.amount)),
                    ("date", json!(a.date)),
                    ("due_date", json!(a.due_date)),
                    ("category", json!(a.category)),
                    ("person", json!(a.person)),
                    ("method", json!(a.method)),
                ],
            )
        }
        "transactions_update" => store::update_transaction(c, args(input)?),
        "transactions_delete" => store::delete(c, &TRANSACTIONS, args(input)?),
        "pots_list" => store::list(c, &POTS, args(input)?),
        "pots_create" => {
            let a: NewPot = args(input)?;
            store::insert(
                c,
                &POTS,
                &[
                    ("name", json!(a.name)),
                    ("target", json!(a.target)),
                    ("target_date", json!(a.target_date)),
                ],
            )
        }
        "pots_update" => store::update(c, &POTS, args(input)?),
        "pots_delete" => store::delete(c, &POTS, args(input)?),
        "pots_move" => store::move_pot(c, args(input)?),
        "cards_pay" => store::pay_card(c, args(input)?),
        "report" => store::report(c, args(input)?),
        _ => Err(format!("unknown tool: {name}")),
    }
}
