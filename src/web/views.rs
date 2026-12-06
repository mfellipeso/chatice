//! Page templates (askama, auto-escaped) and the view models they render.

use crate::i18n;
use crate::store::users::User;
use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;

/// Translation helper available to every template as `tr`.
pub struct Tr {
    pub locale: String,
}

/// A number, by value or by any depth of reference, as askama passes it.
pub trait Num {
    fn num(&self) -> f64;
}
impl Num for f64 {
    fn num(&self) -> f64 {
        *self
    }
}
impl<T: Num + ?Sized> Num for &T {
    fn num(&self) -> f64 {
        (**self).num()
    }
}

impl Tr {
    pub fn new(locale: &str) -> Self {
        Self {
            locale: locale.to_string(),
        }
    }
    pub fn t(&self, key: &str) -> String {
        i18n::t(&self.locale, key)
    }
    pub fn money(&self, value: impl Num) -> String {
        i18n::money(&self.locale, value.num())
    }
    /// The money amount without the currency, as typed in a price field: "27,90".
    pub fn decimal(&self, value: impl Num) -> String {
        self.money(value)
            .trim_start_matches("R$")
            .trim()
            .to_string()
    }
    /// An optional value as text, "" for None.
    pub fn opt<T: std::fmt::Display>(&self, value: &Option<T>) -> String {
        value.as_ref().map(T::to_string).unwrap_or_default()
    }
    pub fn opt_money(&self, value: &Option<f64>) -> String {
        value.map(|v| self.money(v)).unwrap_or_default()
    }
    pub fn opt_decimal(&self, value: &Option<f64>) -> String {
        value.map(|v| self.decimal(v)).unwrap_or_default()
    }
    pub fn date(&self, iso: &str) -> String {
        i18n::date(&self.locale, iso)
    }
    pub fn percent(&self, value: impl Num) -> String {
        format!("{:.0}%", value.num() * 100.0)
    }
    /// "YYYY-MM" as "December 2026" / "Dezembro 2026".
    pub fn month(&self, ym: &str) -> String {
        match (ym.get(..4), ym.get(5..7)) {
            (Some(y), Some(m)) => format!("{} {y}", self.t(&format!("month.{m}"))),
            _ => ym.to_string(),
        }
    }
}

/// Which navigation the base layout shows: "user", "admin" or "" (signed out).
pub type Nav = &'static str;

pub fn render(status: StatusCode, page: impl Template) -> Response {
    match page.render() {
        Ok(html) => (status, Html(html)).into_response(),
        Err(e) => {
            tracing::error!(error = %e, "template render failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[derive(Template)]
#[template(path = "login.html")]
pub struct LoginPage {
    pub tr: Tr,
    pub nav: Nav,
    pub error: Option<String>,
    /// Local path to return to after signing in.
    pub next: String,
    /// What was typed, kept after a failed attempt.
    pub username: String,
}

/// A row of `shopping_lists_list`.
#[derive(Deserialize)]
pub struct ShoppingList {
    pub id: i64,
    pub name: Option<String>,
    pub date: String,
    pub done: bool,
    pub items: i64,
    pub bought: i64,
    pub total: f64,
}

/// A row of `shopping_items_list`.
#[derive(Deserialize)]
pub struct ShoppingItem {
    pub id: i64,
    pub item: String,
    pub qty: Option<String>,
    pub status: String,
    pub price: Option<f64>,
}

/// A row of `cards_list`.
#[derive(Deserialize)]
pub struct Card {
    pub id: i64,
    pub name: String,
    pub last4: Option<String>,
    pub closing_day: Option<i64>,
    pub due_day: Option<i64>,
    pub credit_limit: Option<f64>,
    pub bill: f64,
    pub used: f64,
    pub available: Option<f64>,
}

/// A row of `card_charges_list`.
#[derive(Deserialize)]
pub struct CardCharge {
    pub id: i64,
    pub description: String,
    pub amount: f64,
    pub installments: i64,
    pub date: String,
    /// Installment on the current bill; above `installments` means paid off.
    pub installment: i64,
    pub installment_amount: f64,
    /// The bill (YYYY-MM) of the first installment.
    pub first_bill: String,
}

#[derive(Template)]
#[template(path = "cards.html")]
pub struct CardsPage {
    pub tr: Tr,
    pub nav: Nav,
    pub cards: Vec<Card>,
    pub q: String,
}

#[derive(Template)]
#[template(path = "card.html")]
pub struct CardPage {
    pub tr: Tr,
    pub nav: Nav,
    pub card: Card,
    pub charges: Vec<CardCharge>,
    pub q: String,
    pub month: String,
}

/// A row of `transactions_list`.
#[derive(Deserialize)]
pub struct Txn {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub date: String,
    pub due_date: Option<String>,
    pub paid: bool,
    pub amount: f64,
    pub description: String,
    pub category: Option<String>,
    pub installments: i64,
    pub pot_id: Option<i64>,
}

impl Txn {
    pub fn type_key(&self) -> String {
        format!("type.{}", self.kind)
    }
    /// Only bills are paid by hand here; the rest is settled elsewhere or already paid.
    pub fn payable(&self) -> bool {
        self.kind == "bill"
    }
    /// One-off, bill and income entries can switch between those three types.
    pub fn retypable(&self) -> bool {
        matches!(self.kind.as_str(), "one_off" | "bill" | "income")
    }
    /// Money in (income, money taken out of a pot) shows as positive.
    pub fn incoming(&self) -> bool {
        self.kind == "income" || (self.kind == "saving" && self.amount < 0.0)
    }
}

/// A row of `pots_list`.
#[derive(Deserialize)]
pub struct Pot {
    pub id: i64,
    pub name: String,
    pub target: Option<f64>,
    pub target_date: Option<String>,
    pub balance: f64,
}

impl Pot {
    /// Progress toward the target, 0..=1.
    pub fn progress(&self) -> f64 {
        match self.target {
            Some(t) if t > 0.0 => (self.balance / t).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}

/// A row of `fixed_bills_list`.
#[derive(Deserialize)]
pub struct FixedBill {
    pub id: i64,
    pub name: String,
    pub amount: f64,
    pub due_day: Option<i64>,
    pub method: Option<String>,
    pub paid: bool,
    #[serde(default)]
    pub paid_amount: Option<f64>,
}

/// A row of `wishes_list`.
#[derive(Deserialize)]
pub struct Wish {
    pub id: i64,
    pub item: String,
    pub link: Option<String>,
    pub price: Option<f64>,
    pub bought: bool,
}

impl Wish {
    /// The link as a web address: "example.com/x" opens as https; anything with another
    /// scheme (`javascript:` and the like) or with spaces gets no link.
    pub fn href(&self) -> Option<String> {
        let l = self.link.as_deref()?.trim();
        if l.starts_with("https://") || l.starts_with("http://") {
            Some(l.to_string())
        } else if l.contains('.') && !l.contains(':') && !l.contains(char::is_whitespace) {
            Some(format!("https://{l}"))
        } else {
            None
        }
    }
}

#[derive(Template)]
#[template(path = "transactions.html")]
pub struct TransactionsPage {
    pub tr: Tr,
    pub nav: Nav,
    pub rows: Vec<Txn>,
    pub today: String,
    pub month: String,
    pub q: String,
    pub filter: String,
    pub chips: Vec<Chip>,
    pub money_in: f64,
    pub money_out: f64,
}

#[derive(Template)]
#[template(path = "pots.html")]
pub struct PotsPage {
    pub tr: Tr,
    pub nav: Nav,
    pub pots: Vec<Pot>,
    pub moves: Vec<Txn>,
    pub total: f64,
}

impl PotsPage {
    /// The pot's current name, so moves follow a rename.
    pub fn pot_name(&self, id: &Option<i64>) -> String {
        self.pots
            .iter()
            .find(|p| Some(p.id) == *id)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }
}

#[derive(Template)]
#[template(path = "fixed.html")]
pub struct FixedPage {
    pub tr: Tr,
    pub nav: Nav,
    pub fixed: Vec<FixedBill>,
    /// YYYY-MM, sent when a box is checked.
    pub month: String,
    pub unpaid: f64,
    pub paid: f64,
}

#[derive(Template)]
#[template(path = "wishes.html")]
pub struct WishesPage {
    pub tr: Tr,
    pub nav: Nav,
    pub wishes: Vec<Wish>,
    pub total: f64,
}

/// `balance` tool output.
#[derive(Deserialize)]
pub struct Balance {
    pub to_receive: f64,
    pub money_in: f64,
    pub spent: f64,
    pub balance: f64,
}

/// A row of `income_sources_list`.
#[derive(Deserialize)]
pub struct IncomeSource {
    pub id: i64,
    pub name: String,
    pub person: Option<String>,
    pub amount: f64,
    pub pay_day: Option<i64>,
    /// Marked received for the month shown.
    pub paid: bool,
}

/// A row of `deposits_list`.
#[derive(Deserialize)]
pub struct Deposit {
    pub id: i64,
    pub date: String,
    pub description: String,
    pub person: Option<String>,
    pub amount: f64,
}

#[derive(Template)]
#[template(path = "balance.html")]
pub struct BalancePage {
    pub tr: Tr,
    pub nav: Nav,
    pub balance: Balance,
    pub incomes: Vec<IncomeSource>,
    pub deposits: Vec<Deposit>,
    /// The month shown (YYYY-MM).
    pub month: String,
    /// Household members (display names) for the "who" select, and the signed-in one.
    pub people: Vec<String>,
    pub me: String,
}

impl BalancePage {
    pub fn known(&self, person: &str) -> bool {
        person.is_empty() || self.people.iter().any(|p| p == person)
    }
}

#[derive(Deserialize)]
pub struct CategoryTotal {
    pub category: String,
    pub total: f64,
}

#[derive(Deserialize)]
pub struct Report {
    pub total: f64,
    pub by_category: Vec<CategoryTotal>,
}

#[derive(Template)]
#[template(path = "home.html")]
pub struct HomePage {
    pub tr: Tr,
    pub nav: Nav,
    /// Open shopping lists.
    pub lists: Vec<ShoppingList>,
    /// Pending items across the open lists.
    pub missing: i64,
    pub report: Report,
    pub ov: Overview,
    pub prev: String,
    pub next: String,
}

impl HomePage {
    /// Short month label for the chart: "dez".
    pub fn short(&self, month: &str) -> String {
        self.tr.month(month).chars().take(3).collect()
    }
}

/// The `overview` tool output.
#[derive(Deserialize)]
pub struct Overview {
    pub month: String,
    pub today: Option<i64>,
    pub income: OverviewIncome,
    pub out: OverviewOut,
    pub paid_out: f64,
    pub spare: f64,
    pub agenda: Vec<Due>,
    pub cards: Vec<CardMeter>,
    pub pots: Vec<Pot>,
    pub history: Vec<MonthFlow>,
}

#[derive(Deserialize)]
pub struct OverviewIncome {
    pub money_in: f64,
    pub received: f64,
}

#[derive(Deserialize)]
pub struct OverviewOut {
    pub cards: f64,
    pub bills: f64,
    pub fixed: f64,
    pub spend: f64,
    pub savings: f64,
    pub total: f64,
}

#[derive(Deserialize)]
pub struct Due {
    pub id: i64,
    pub day: i64,
    pub kind: String,
    pub name: String,
    pub amount: f64,
    pub status: String,
}

/// Position of a day on the 1..31 strip, in percent.
fn strip_left(day: i64) -> String {
    format!("{:.2}", (day as f64 - 0.5) / 31.0 * 100.0)
}

impl Due {
    /// Position on the 1..31 strip, in percent.
    pub fn left(&self) -> String {
        strip_left(self.day)
    }
    pub fn done(&self) -> bool {
        matches!(self.status.as_str(), "paid" | "received")
    }
    pub fn icon(&self) -> &'static str {
        match self.kind.as_str() {
            "income" => "in",
            "fixed" => "repeat",
            "card" => "card",
            _ => "bill",
        }
    }
    pub fn status_key(&self) -> String {
        format!("status.{}", self.status)
    }
    /// Where the paid (received) check PATCHes {"paid": bool}.
    pub fn pay_url(&self, month: &str) -> String {
        match self.kind.as_str() {
            "bill" => format!("/transactions/{}", self.id),
            "fixed" => format!("/fixed/{}/months/{month}", self.id),
            "card" => format!("/cards/{}/bills/{month}", self.id),
            "income" => format!("/balance/incomes/{}/months/{month}", self.id),
            _ => String::new(),
        }
    }
}

#[derive(Deserialize)]
pub struct CardMeter {
    pub name: String,
    pub last4: Option<String>,
    pub limit: Option<f64>,
    pub bill: f64,
    pub used: f64,
    pub due_day: Option<i64>,
    pub closing_day: Option<i64>,
}

impl CardMeter {
    pub fn used_pct(&self) -> f64 {
        match self.limit {
            Some(l) if l > 0.0 => (self.used / l).min(1.0),
            _ => 0.0,
        }
    }
}

#[derive(Deserialize)]
pub struct MonthFlow {
    pub month: String,
    pub money_in: f64,
    pub money_out: f64,
}

/// One slice of "where the money goes".
pub struct Slice {
    pub key: &'static str,
    pub class: &'static str,
    pub value: f64,
    /// Width in the bar, percent.
    pub width: String,
    /// Share of the money in.
    pub share: f64,
}

impl Overview {
    pub fn flow(&self) -> Vec<Slice> {
        let base = self.income.money_in.max(self.out.total).max(0.01);
        let mut parts = vec![
            ("home.flow_cards", "cards", self.out.cards),
            ("home.flow_bills", "bills", self.out.bills),
            ("home.flow_fixed", "fixed", self.out.fixed),
            ("home.flow_spend", "spend", self.out.spend),
            ("home.flow_savings", "savings", self.out.savings),
        ];
        if self.spare > 0.0 {
            parts.push(("home.flow_spare", "spare", self.spare));
        }
        parts
            .into_iter()
            .map(|(key, class, value)| Slice {
                key,
                class,
                value,
                width: format!("{:.2}", value / base * 100.0),
                share: if self.income.money_in > 0.0 {
                    value / self.income.money_in
                } else {
                    0.0
                },
            })
            .collect()
    }
    /// Bar height in the 6-month chart, percent of the tallest bar.
    pub fn height(&self, v: &f64) -> String {
        let max = self
            .history
            .iter()
            .flat_map(|h| [h.money_in, h.money_out])
            .fold(0.01, f64::max);
        format!("{:.1}", v / max * 100.0)
    }
    pub fn left_to_pay(&self) -> f64 {
        (self.out.total - self.paid_out).max(0.0)
    }
    /// Unpaid amount of one agenda kind.
    pub fn due(&self, kind: &str) -> f64 {
        self.agenda
            .iter()
            .filter(|d| d.kind == kind && !d.done())
            .map(|d| d.amount)
            .sum()
    }
    pub fn count(&self, kind: &str, status: &str) -> usize {
        self.agenda
            .iter()
            .filter(|d| d.kind == kind && d.status == status)
            .count()
    }
    pub fn total(&self, kind: &str) -> usize {
        self.agenda.iter().filter(|d| d.kind == kind).count()
    }
    pub fn today_left(&self) -> Option<String> {
        self.today.map(strip_left)
    }
}

/// A filter link: its href (query string), i18n label key and whether it is the active one.
pub struct Chip {
    pub href: String,
    pub label: &'static str,
    pub active: bool,
}

#[derive(Template)]
#[template(path = "shopping.html")]
pub struct ShoppingListsPage {
    pub tr: Tr,
    pub nav: Nav,
    pub lists: Vec<ShoppingList>,
    pub chips: Vec<Chip>,
    pub status: String,
    pub q: String,
    /// YYYY-MM filter, "" for all months.
    pub month: String,
}

#[derive(Template)]
#[template(path = "shopping_list.html")]
pub struct ShoppingListPage {
    pub tr: Tr,
    pub nav: Nav,
    pub list: ShoppingList,
    pub items: Vec<ShoppingItem>,
    pub chips: Vec<Chip>,
    pub status: String,
    pub q: String,
}

#[derive(Template)]
#[template(path = "profile.html")]
pub struct ProfilePage {
    pub tr: Tr,
    pub nav: Nav,
    pub user: User,
    /// i18n key of a status message.
    pub notice: Option<&'static str>,
    pub error: Option<&'static str>,
    pub locales: [&'static str; 2],
}

#[derive(Template)]
#[template(path = "admin.html")]
pub struct AdminPage {
    pub tr: Tr,
    pub nav: Nav,
    pub users: Vec<User>,
    pub error: Option<&'static str>,
    pub locales: [&'static str; 2],
    /// What was typed in the new-user form, kept after an error.
    pub typed: Typed,
}

/// The new-user form as typed (the password is never echoed back).
#[derive(Default)]
pub struct Typed {
    pub username: String,
    pub display_name: String,
    pub phone: String,
    pub locale: String,
    pub pronouns: String,
}

#[derive(Template)]
#[template(path = "whatsapp.html")]
pub struct WhatsappPage {
    pub tr: Tr,
    pub nav: Nav,
    pub status: &'static str,
    pub qr_svg: Option<String>,
    pub pair_code: Option<String>,
    pub refresh: bool,
}

#[derive(Template)]
#[template(path = "consent.html")]
pub struct ConsentPage {
    pub tr: Tr,
    pub nav: Nav,
    pub client_name: String,
    pub user_name: String,
    /// The authorization request, echoed back as hidden fields.
    pub fields: Vec<(&'static str, String)>,
}
