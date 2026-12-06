//! Domain layer: the input types every adapter speaks. No I/O here.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Query model shared by every `*_list` tool and `GET /api/{resource}`.
#[derive(Deserialize, Serialize, JsonSchema, Default)]
pub struct ListQuery {
    /// Case-insensitive text search over the resource's text columns.
    pub search: Option<String>,
    /// Comma-separated fields to return, e.g. "id,amount". Defaults to all.
    pub fields: Option<String>,
    /// 1-based page number. Default 1.
    pub page: Option<u32>,
    /// Page size, 1..=100. Default 20.
    pub per_page: Option<u32>,
    /// Comma-separated fields to sort by; prefix with '-' for descending, e.g. "-status,item".
    pub sort: Option<String>,
    /// Filter by month, format YYYY-MM (expenses, incomes).
    pub month: Option<String>,
    /// Filter by person (expenses, incomes).
    pub person: Option<String>,
    /// Filter by category (expenses).
    pub category: Option<String>,
    /// Filter by done flag (shopping lists).
    pub done: Option<bool>,
    /// Filter by item status: pending, bought or ignored (shopping items).
    pub status: Option<String>,
    /// Filter by shopping list id (shopping items).
    pub list_id: Option<i64>,
    /// Filter by id (shopping lists, cards), to read one.
    pub id: Option<i64>,
    /// Filter by card id (card charges).
    pub card_id: Option<i64>,
    /// Filter by paid flag (bills).
    pub paid: Option<bool>,
    /// Filter the ledger (transactions) by type: one_off, bill, fixed, card, installments, income, saving.
    pub r#type: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewExpense {
    /// Amount in BRL, e.g. 23.90.
    pub amount: f64,
    /// What was bought.
    pub description: String,
    /// Category, e.g. groceries, rent, utilities, delivery, transport, health, leisure.
    pub category: String,
    /// Who paid.
    pub person: String,
    /// YYYY-MM-DD. Defaults to today.
    pub date: Option<String>,
    /// Whether the expense is split by the household. Default true.
    pub shared: Option<bool>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewShoppingList {
    /// Optional name, e.g. the store.
    pub name: Option<String>,
    /// YYYY-MM-DD. Defaults to today.
    pub date: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct NewShoppingItem {
    /// Item that is missing at home.
    pub item: String,
    /// Optional quantity, e.g. "2 kg".
    pub qty: Option<String>,
    /// List to add to. Defaults to the newest open list; a new list starts when none is open.
    pub list_id: Option<i64>,
    /// Price in BRL, when known.
    pub price: Option<f64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewCard {
    /// Card name, e.g. the bank.
    pub name: String,
    /// Last four digits.
    pub last4: Option<String>,
    /// Day of the month the bill closes; purchases on or after it go to the next bill.
    pub closing_day: Option<i64>,
    /// Day of the month the bill is due.
    pub due_day: Option<i64>,
    /// Credit limit in BRL.
    pub credit_limit: Option<f64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewCardCharge {
    pub card_id: i64,
    /// What was bought.
    pub description: String,
    /// Total amount in BRL (all installments together).
    pub amount: Option<f64>,
    /// Number of installments. Default 1.
    pub installments: Option<i64>,
    /// Purchase date, YYYY-MM-DD. Defaults to today.
    pub date: Option<String>,
    /// Category, e.g. "clothes".
    pub category: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewIncomeSource {
    /// What the income is, e.g. "Salary".
    pub name: String,
    /// Who receives it.
    pub person: Option<String>,
    /// Monthly amount in BRL.
    pub amount: Option<f64>,
    /// Day of the month it is paid (1-31).
    pub pay_day: Option<i64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewDeposit {
    /// Where the money came from, e.g. "freelance".
    pub description: String,
    /// Amount in BRL.
    pub amount: Option<f64>,
    /// Who received it.
    pub person: Option<String>,
    /// YYYY-MM-DD. Defaults to today.
    pub date: Option<String>,
}

#[derive(Deserialize, JsonSchema, Default)]
pub struct BalanceQuery {
    /// YYYY-MM. Defaults to the current month.
    pub month: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct FixedPayment {
    /// Fixed bill (or card) id.
    pub id: i64,
    /// YYYY-MM.
    pub month: String,
    /// true marks the month paid, false unmarks it.
    pub paid: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewBill {
    /// What the bill is, e.g. "Water".
    pub description: String,
    /// Amount in BRL.
    pub amount: Option<f64>,
    /// Due date, YYYY-MM-DD.
    pub due_date: Option<String>,
    /// Category, e.g. "home".
    pub category: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewFixedBill {
    /// What it is, e.g. "Internet".
    pub name: String,
    /// Monthly amount in BRL.
    pub amount: Option<f64>,
    /// Day of the month it is due.
    pub due_day: Option<i64>,
    /// How it is paid, e.g. "pix".
    pub method: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewWish {
    /// What is wanted, e.g. "TV".
    pub item: String,
    /// Where it was seen.
    pub link: Option<String>,
    /// Price seen, in BRL.
    pub price: Option<f64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewTransaction {
    /// What it is, e.g. "Pharmacy".
    pub description: Option<String>,
    /// Amount in BRL.
    pub amount: Option<f64>,
    /// YYYY-MM-DD. Defaults to today.
    pub date: Option<String>,
    /// Due date YYYY-MM-DD: makes it a bill (boleto) to pay.
    pub due_date: Option<String>,
    pub category: Option<String>,
    /// Who paid.
    pub person: Option<String>,
    /// pix, boleto, debit, cash, ...
    pub method: Option<String>,
    /// one_off (default), bill or income.
    pub r#type: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct NewPot {
    /// e.g. "Cofrinho", "Viagem".
    pub name: String,
    /// Goal in BRL.
    pub target: Option<f64>,
    /// Goal date YYYY-MM-DD.
    pub target_date: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct PotMove {
    pub pot_id: i64,
    /// BRL; positive puts money in the pot, negative takes it out.
    pub amount: f64,
    /// YYYY-MM-DD. Defaults to today.
    pub date: Option<String>,
    /// Why, e.g. "sobra de dezembro".
    pub description: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct Update {
    pub id: i64,
    /// Fields to change, e.g. {"done": true}.
    pub set: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
pub struct Id {
    pub id: i64,
}

#[derive(Deserialize, JsonSchema)]
pub struct ReportQuery {
    /// YYYY-MM.
    pub month: String,
}
