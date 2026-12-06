//! Resource metadata: which fields each table exposes, searches and filters on.

use super::crud::{Kind, PLAIN, Resource};

/// Plain day-to-day spending: expenses that are not bills, card purchases or fixed bills.
pub const SPEND: &str =
    "kind = 'expense' AND due_date IS NULL AND card_id IS NULL AND recurrence_id IS NULL";
/// Bills (boletos): expenses with a due date.
pub const BILL: &str =
    "kind = 'expense' AND due_date IS NOT NULL AND card_id IS NULL AND recurrence_id IS NULL";

/// What a ledger row is, from what it is linked to.
macro_rules! ledger_type {
    () => {
        "(CASE WHEN kind = 'income' THEN 'income' WHEN kind = 'saving' THEN 'saving' \
         WHEN recurrence_id IS NOT NULL THEN 'fixed' \
         WHEN card_id IS NOT NULL THEN (CASE WHEN installments > 1 THEN 'installments' ELSE 'card' END) \
         WHEN due_date IS NOT NULL THEN 'bill' ELSE 'one_off' END)"
    };
}

/// The whole ledger.
pub const TRANSACTIONS: Resource = Resource {
    table: "transactions",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("kind", "kind", Kind::Text, false),
        ("type", ledger_type!(), Kind::Text, false),
        ("date", "date", Kind::Text, true),
        ("due_date", "due_date", Kind::Text, true),
        ("paid", "paid_at", Kind::Stamp, true),
        // A bill already paid: what sinks to the bottom of the ledger.
        (
            "done",
            "(due_date IS NOT NULL AND paid_at IS NOT NULL)",
            Kind::Bool,
            false,
        ),
        ("amount", "amount_cents", Kind::Money, true),
        ("description", "description", Kind::Text, true),
        ("category", "category", Kind::Text, true),
        ("person", "person", Kind::Text, true),
        ("shared", "shared", Kind::Bool, true),
        ("method", "method", Kind::Text, true),
        ("card_id", "card_id", Kind::Int, false),
        ("installments", "installments", Kind::Int, false),
        ("pot_id", "pot_id", Kind::Int, false),
        (
            "pot",
            "(SELECT name FROM pots WHERE pots.id = transactions.pot_id)",
            Kind::Text,
            false,
        ),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["description", "category", "person"],
    filters: &[
        ("month", "substr(COALESCE(due_date, date), 1, 7)"),
        ("type", ledger_type!()),
        ("person", "person"),
        ("category", "category"),
        ("card_id", "card_id"),
        ("paid", "(paid_at IS NOT NULL)"),
    ],
    default_sort: "-date",
    fixed: &[("kind", "'expense'")],
    ..PLAIN
};

pub const EXPENSES: Resource = Resource {
    scope: SPEND,
    fixed: &[("kind", "'expense'")],
    table: "transactions",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("date", "date", Kind::Text, true),
        ("person", "person", Kind::Text, true),
        ("amount", "amount_cents", Kind::Money, true),
        ("category", "category", Kind::Text, true),
        ("description", "description", Kind::Text, true),
        ("shared", "shared", Kind::Bool, true),
    ],
    search: &["description", "category", "person"],
    filters: &[
        ("month", "substr(date, 1, 7)"),
        ("person", "person"),
        ("category", "category"),
    ],
    default_sort: "-date",
};

pub const SHOPPING_LISTS: Resource = Resource {
    table: "shopping_lists",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("name", "name", Kind::Text, true),
        ("date", "date", Kind::Text, true),
        ("done", "done", Kind::Bool, true),
        (
            "items",
            "(SELECT COUNT(*) FROM shopping_items i WHERE i.list_id = shopping_lists.id AND i.status <> 'ignored')",
            Kind::Int,
            false,
        ),
        (
            "bought",
            "(SELECT COUNT(*) FROM shopping_items i WHERE i.list_id = shopping_lists.id AND i.status = 'bought')",
            Kind::Int,
            false,
        ),
        (
            "total",
            "(SELECT COALESCE(SUM(price_cents), 0) FROM shopping_items i WHERE i.list_id = shopping_lists.id AND i.status = 'bought')",
            Kind::Money,
            false,
        ),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["name"],
    filters: &[
        ("id", "id"),
        ("done", "done"),
        ("month", "substr(date, 1, 7)"),
    ],
    // Open lists first, newest first.
    default_sort: "done,-date",
    ..PLAIN
};

pub const SHOPPING_ITEMS: Resource = Resource {
    table: "shopping_items",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("list_id", "list_id", Kind::Int, true),
        ("item", "item", Kind::Text, true),
        ("qty", "qty", Kind::Text, true),
        ("status", "status", Kind::Text, true),
        ("price", "price_cents", Kind::Money, true),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["item"],
    filters: &[("list_id", "list_id"), ("status", "status")],
    // pending, ignored, then bought (checked items sink), alphabetical within each.
    default_sort: "-status,item",
    ..PLAIN
};

/// Bill a date falls on, as a month index (year * 12 + month): purchases on or after the
/// closing day go to the next bill. A card without a closing day bills by calendar month.
macro_rules! bill_index {
    ($date:literal, $close:literal) => {
        concat!(
            "(CAST(strftime('%Y', ",
            $date,
            ") AS INTEGER) * 12 + CAST(strftime('%m', ",
            $date,
            ") AS INTEGER) + (CAST(strftime('%d', ",
            $date,
            ") AS INTEGER) >= ",
            $close,
            "))"
        )
    };
}

/// Bills between a charge's first bill and the current one (0 = first installment now).
macro_rules! bills_since {
    ($date:literal, $close:literal) => {
        concat!(
            "(",
            "(CAST(strftime('%Y', 'now', 'localtime') AS INTEGER) * 12 + CAST(strftime('%m', 'now', 'localtime') AS INTEGER))",
            " - ",
            bill_index!($date, $close),
            ")"
        )
    };
}

/// Charges of the card, for the card's computed columns.
macro_rules! over_charges {
    ($($expr:tt)*) => {
        concat!(
            "(SELECT COALESCE(SUM(", $($expr)*, "), 0) FROM transactions ch WHERE ch.card_id = cards.id)"
        )
    };
}

macro_rules! card_k {
    () => {
        bills_since!("ch.date", "COALESCE(cards.closing_day, 32)")
    };
}

/// A bill: its installment of every charge, given k (bills since the charge's first bill).
macro_rules! card_bill {
    ($($k:tt)*) => {
        over_charges!(concat!(
            "CASE WHEN ",
            $($k)*,
            " BETWEEN 0 AND ch.installments - 1 THEN ch.amount_cents / ch.installments + (",
            $($k)*,
            " = 0) * (ch.amount_cents % ch.installments) ELSE 0 END"
        ))
    };
}

// What is still owed on each charge: installments of past bills are paid; the first
// installment carries the cents that do not divide evenly. Once the current bill is marked
// paid (card_bills, keyed by the bill's month), it no longer holds the limit either.
macro_rules! card_used {
    () => {
        concat!(
            "(",
            over_charges!(concat!(
                "ch.amount_cents - CASE WHEN ",
                card_k!(),
                " <= 0 THEN 0 ELSE MIN(ch.installments, ",
                card_k!(),
                ") * (ch.amount_cents / ch.installments) + ch.amount_cents % ch.installments END"
            )),
            " - CASE WHEN EXISTS (SELECT 1 FROM card_bills b WHERE b.card_id = cards.id AND b.month = strftime('%Y-%m', 'now', 'localtime')) THEN ",
            card_bill!(card_k!()),
            " ELSE 0 END)"
        )
    };
}

/// What is still owed on the card (cents).
pub const CARD_USED: &str = card_used!();

/// The bill of each card in bill number ?2 (year * 12 + month of the closing), in cents.
pub const CARD_BILL: &str = card_bill!(
    "(?2 - ",
    bill_index!("ch.date", "COALESCE(cards.closing_day, 32)"),
    ")"
);

pub const CARDS: Resource = Resource {
    table: "cards",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("name", "name", Kind::Text, true),
        ("last4", "last4", Kind::Text, true),
        ("closing_day", "closing_day", Kind::Int, true),
        ("due_day", "due_day", Kind::Int, true),
        ("credit_limit", "limit_cents", Kind::Money, true),
        ("bill", card_bill!(card_k!()), Kind::Money, false),
        ("used", CARD_USED, Kind::Money, false),
        (
            "available",
            concat!("(limit_cents - ", card_used!(), ")"),
            Kind::Money,
            false,
        ),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["name", "last4"],
    filters: &[("id", "id")],
    default_sort: "name",
    ..PLAIN
};

pub const CARD_CHARGES: Resource = Resource {
    scope: "card_id IS NOT NULL",
    fixed: &[("kind", "'expense'"), ("method", "'card'")],
    table: "transactions",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("card_id", "card_id", Kind::Int, true),
        ("description", "description", Kind::Text, true),
        ("amount", "amount_cents", Kind::Money, true),
        ("installments", "installments", Kind::Int, true),
        ("date", "date", Kind::Text, true),
        ("category", "category", Kind::Text, true),
        (
            "installment",
            concat!(
                bills_since!(
                    "date",
                    "COALESCE((SELECT closing_day FROM cards k WHERE k.id = transactions.card_id), 32)"
                ),
                " + 1"
            ),
            Kind::Int,
            false,
        ),
        (
            "installment_amount",
            "(amount_cents / installments)",
            Kind::Money,
            false,
        ),
        // The bill (YYYY-MM) the first installment falls in.
        (
            "first_bill",
            concat!(
                "(SELECT printf('%04d-%02d', (i - 1) / 12, (i - 1) % 12 + 1) FROM (SELECT ",
                bill_index!(
                    "date",
                    "COALESCE((SELECT closing_day FROM cards k WHERE k.id = transactions.card_id), 32)"
                ),
                " AS i))"
            ),
            Kind::Text,
            false,
        ),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["description"],
    filters: &[("card_id", "card_id"), ("month", "substr(date, 1, 7)")],
    default_sort: "-date",
};

pub const INCOME_SOURCES: Resource = Resource {
    scope: "kind = 'income'",
    fixed: &[("kind", "'income'")],
    table: "recurrences",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("name", "description", Kind::Text, true),
        ("person", "person", Kind::Text, true),
        ("amount", "amount_cents", Kind::Money, true),
        ("pay_day", "day", Kind::Int, true),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["description", "person"],
    filters: &[("person", "person")],
    default_sort: "pay_day,name",
};

pub const DEPOSITS: Resource = Resource {
    scope: "kind = 'income' AND recurrence_id IS NULL",
    fixed: &[("kind", "'income'")],
    table: "transactions",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("date", "date", Kind::Text, true),
        ("description", "description", Kind::Text, true),
        ("person", "person", Kind::Text, true),
        ("amount", "amount_cents", Kind::Money, true),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["description", "person"],
    filters: &[("month", "substr(date, 1, 7)"), ("person", "person")],
    default_sort: "-date",
};

pub const BILLS: Resource = Resource {
    scope: BILL,
    fixed: &[("kind", "'expense'"), ("method", "'boleto'")],
    table: "transactions",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("description", "description", Kind::Text, true),
        ("amount", "amount_cents", Kind::Money, true),
        ("due_date", "due_date", Kind::Text, true),
        ("paid", "paid_at", Kind::Stamp, true),
        ("category", "category", Kind::Text, true),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["description"],
    filters: &[
        ("paid", "(paid_at IS NOT NULL)"),
        ("month", "substr(due_date, 1, 7)"),
    ],
    // Unpaid first, soonest due first.
    default_sort: "paid,due_date",
};

pub const FIXED_BILLS: Resource = Resource {
    scope: "kind = 'expense'",
    fixed: &[("kind", "'expense'")],
    table: "recurrences",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("name", "description", Kind::Text, true),
        ("amount", "amount_cents", Kind::Money, true),
        ("due_day", "day", Kind::Int, true),
        ("method", "method", Kind::Text, true),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["description", "method"],
    filters: &[],
    default_sort: "due_day,name",
};

pub const WISHES: Resource = Resource {
    table: "wishes",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("item", "item", Kind::Text, true),
        ("link", "link", Kind::Text, true),
        ("price", "price_cents", Kind::Money, true),
        ("bought", "bought", Kind::Bool, true),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["item"],
    filters: &[("month", "substr(created_at, 1, 7)")],
    default_sort: "bought,item",
    ..PLAIN
};

/// Savings boxes ("cofrinho"); the balance is the sum of the money moved in and out.
pub const POTS: Resource = Resource {
    table: "pots",
    cols: &[
        ("id", "id", Kind::Int, false),
        ("name", "name", Kind::Text, true),
        ("target", "target_cents", Kind::Money, true),
        ("target_date", "target_date", Kind::Text, true),
        (
            "balance",
            "(SELECT COALESCE(SUM(amount_cents), 0) FROM transactions t WHERE t.pot_id = pots.id)",
            Kind::Money,
            false,
        ),
        ("created_at", "created_at", Kind::Text, false),
    ],
    search: &["name"],
    filters: &[("id", "id")],
    default_sort: "name",
    ..PLAIN
};
