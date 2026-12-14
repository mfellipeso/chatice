package repository

import (
	"fmt"
	"strings"
)

// Spend is day-to-day spending: expenses that are not bills, card purchases or fixed bills.
const Spend = "kind = 'expense' AND due_date IS NULL AND card_id IS NULL AND recurrence_id IS NULL"

// Bill is a bill (boleto): an expense with a due date.
const Bill = "kind = 'expense' AND due_date IS NOT NULL AND card_id IS NULL AND recurrence_id IS NULL"

// ledgerType is what a ledger row is, from what it is linked to.
const ledgerType = "(CASE WHEN kind = 'income' THEN 'income' WHEN kind = 'saving' THEN 'saving' " +
	"WHEN recurrence_id IS NOT NULL THEN 'fixed' " +
	"WHEN card_id IS NOT NULL THEN (CASE WHEN installments > 1 THEN 'installments' ELSE 'card' END) " +
	"WHEN due_date IS NOT NULL THEN 'bill' ELSE 'one_off' END)"

// billIndex is the bill a date falls on, as a month index (year * 12 + month): purchases on or
// after the closing day go to the next bill. A card without a closing day bills by calendar month.
func billIndex(date, closing string) string {
	return fmt.Sprintf("(CAST(strftime('%%Y', %[1]s) AS INTEGER) * 12 + CAST(strftime('%%m', %[1]s) AS INTEGER) + (CAST(strftime('%%d', %[1]s) AS INTEGER) >= %[2]s))", date, closing)
}

const nowIndex = "(CAST(strftime('%Y', 'now', 'localtime') AS INTEGER) * 12 + CAST(strftime('%m', 'now', 'localtime') AS INTEGER))"

// billsSince counts the bills between a charge's first bill and the current one (0 = first now).
func billsSince(date, closing string) string {
	return "(" + nowIndex + " - " + billIndex(date, closing) + ")"
}

func overCharges(expr string) string {
	return "(SELECT COALESCE(SUM(" + expr + "), 0) FROM transactions ch WHERE ch.card_id = cards.id)"
}

var cardK = billsSince("ch.date", "COALESCE(cards.closing_day, 32)")

// cardBill is a bill, given k (bills since each charge's first bill): the installment of every
// charge it holds. The first installment carries the cents that do not divide evenly.
func cardBill(k string) string {
	return overCharges(strings.ReplaceAll(
		"CASE WHEN K BETWEEN 0 AND ch.installments - 1 THEN ch.amount_cents / ch.installments + (K = 0) * (ch.amount_cents % ch.installments) ELSE 0 END", "K", k))
}

// CardUsed is what is still owed on the card: installments of past bills are paid, and once the
// current bill is marked paid it no longer holds the limit either.
var CardUsed = "(" + overCharges(strings.ReplaceAll(
	"ch.amount_cents - CASE WHEN K <= 0 THEN 0 ELSE MIN(ch.installments, K) * (ch.amount_cents / ch.installments) + ch.amount_cents % ch.installments END", "K", cardK)) +
	" - CASE WHEN EXISTS (SELECT 1 FROM card_bills b WHERE b.card_id = cards.id AND b.month = strftime('%Y-%m', 'now', 'localtime')) THEN " +
	cardBill(cardK) + " ELSE 0 END)"

// CardBillOf is each card's bill number ?2 (a month index of the closing), in cents.
var CardBillOf = cardBill("(?2 - " + billIndex("ch.date", "COALESCE(cards.closing_day, 32)") + ")")

const chargeClosing = "COALESCE((SELECT closing_day FROM cards k WHERE k.id = transactions.card_id), 32)"

// Transactions is the whole ledger.
var Transactions = Resource{
	Table: "transactions",
	Cols: []Col{
		{"id", "id", Int, false},
		{"kind", "kind", Text, false},
		{"type", ledgerType, Text, false},
		{"date", "date", Text, true},
		{"due_date", "due_date", Text, true},
		{"paid", "paid_at", Stamp, true},
		// A bill already paid: what sinks to the bottom of the ledger.
		{"done", "(due_date IS NOT NULL AND paid_at IS NOT NULL)", Bool, false},
		{"amount", "amount_cents", Money, true},
		{"description", "description", Text, true},
		{"category", "category", Text, true},
		{"person", "person", Text, true},
		{"shared", "shared", Bool, true},
		{"method", "method", Text, true},
		{"card_id", "card_id", Int, false},
		{"installments", "installments", Int, false},
		{"pot_id", "pot_id", Int, false},
		{"pot", "(SELECT name FROM pots WHERE pots.id = transactions.pot_id)", Text, false},
		{"created_at", "created_at", Text, false},
	},
	Search: []string{"description", "category", "person"},
	Filters: map[string]string{
		"month":    "substr(COALESCE(due_date, date), 1, 7)",
		"type":     ledgerType,
		"person":   "person",
		"category": "category",
		"card_id":  "card_id",
		"paid":     "(paid_at IS NOT NULL)",
	},
	DefaultSort: "-date,-id",
	Scope:       "1 = 1",
	Fixed:       map[string]string{"kind": "'expense'"},
}

var Expenses = Resource{
	Table: "transactions",
	Cols: []Col{
		{"id", "id", Int, false},
		{"date", "date", Text, true},
		{"person", "person", Text, true},
		{"amount", "amount_cents", Money, true},
		{"category", "category", Text, true},
		{"description", "description", Text, true},
		{"shared", "shared", Bool, true},
	},
	Search:      []string{"description", "category", "person"},
	Filters:     map[string]string{"month": "substr(date, 1, 7)", "person": "person", "category": "category"},
	DefaultSort: "-date,-id",
	Scope:       Spend,
	Fixed:       map[string]string{"kind": "'expense'"},
}

var ShoppingLists = Resource{
	Table: "shopping_lists",
	Cols: []Col{
		{"id", "id", Int, false},
		{"name", "name", Text, true},
		{"date", "date", Text, true},
		{"done", "done", Bool, true},
		{"items", "(SELECT COUNT(*) FROM shopping_items i WHERE i.list_id = shopping_lists.id AND i.status <> 'ignored')", Int, false},
		{"bought", "(SELECT COUNT(*) FROM shopping_items i WHERE i.list_id = shopping_lists.id AND i.status = 'bought')", Int, false},
		{"total", "(SELECT COALESCE(SUM(price_cents), 0) FROM shopping_items i WHERE i.list_id = shopping_lists.id AND i.status = 'bought')", Money, false},
		{"created_at", "created_at", Text, false},
	},
	Search:  []string{"name"},
	Filters: map[string]string{"id": "id", "done": "done", "month": "substr(date, 1, 7)"},
	// Open lists first, newest first.
	DefaultSort: "done,-date,-id",
	Scope:       "1 = 1",
}

var ShoppingItems = Resource{
	Table: "shopping_items",
	Cols: []Col{
		{"id", "id", Int, false},
		{"list_id", "list_id", Int, true},
		{"item", "item", Text, true},
		{"qty", "qty", Text, true},
		{"status", "status", Text, true},
		{"price", "price_cents", Money, true},
		{"created_at", "created_at", Text, false},
	},
	Search:  []string{"item"},
	Filters: map[string]string{"list_id": "list_id", "status": "status"},
	// Pending, ignored, then bought (checked items sink), alphabetical within each.
	DefaultSort: "-status,item",
	Scope:       "1 = 1",
}

var Cards = Resource{
	Table: "cards",
	Cols: []Col{
		{"id", "id", Int, false},
		{"name", "name", Text, true},
		{"last4", "last4", Text, true},
		{"closing_day", "closing_day", Int, true},
		{"due_day", "due_day", Int, true},
		{"credit_limit", "limit_cents", Money, true},
		{"bill", cardBill(cardK), Money, false},
		{"used", CardUsed, Money, false},
		{"available", "(limit_cents - " + CardUsed + ")", Money, false},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"name", "last4"},
	Filters:     map[string]string{"id": "id"},
	DefaultSort: "name",
	Scope:       "1 = 1",
}

var CardCharges = Resource{
	Table: "transactions",
	Cols: []Col{
		{"id", "id", Int, false},
		{"card_id", "card_id", Int, true},
		{"description", "description", Text, true},
		{"amount", "amount_cents", Money, true},
		{"installments", "installments", Int, true},
		{"date", "date", Text, true},
		{"category", "category", Text, true},
		{"installment", billsSince("date", chargeClosing) + " + 1", Int, false},
		{"installment_amount", "(amount_cents / installments)", Money, false},
		// The bill (YYYY-MM) the first installment falls in.
		{"first_bill", "(SELECT printf('%04d-%02d', (i - 1) / 12, (i - 1) % 12 + 1) FROM (SELECT " + billIndex("date", chargeClosing) + " AS i))", Text, false},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"description"},
	Filters:     map[string]string{"card_id": "card_id", "month": "substr(date, 1, 7)", "category": "category"},
	DefaultSort: "-date,-id",
	Scope:       "card_id IS NOT NULL",
	Fixed:       map[string]string{"kind": "'expense'", "method": "'card'"},
}

var IncomeSources = Resource{
	Table: "recurrences",
	Cols: []Col{
		{"id", "id", Int, false},
		{"name", "description", Text, true},
		{"person", "person", Text, true},
		{"amount", "amount_cents", Money, true},
		{"pay_day", "day", Int, true},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"description", "person"},
	Filters:     map[string]string{"person": "person"},
	DefaultSort: "pay_day,name",
	Scope:       "kind = 'income'",
	Fixed:       map[string]string{"kind": "'income'"},
}

var Deposits = Resource{
	Table: "transactions",
	Cols: []Col{
		{"id", "id", Int, false},
		{"date", "date", Text, true},
		{"description", "description", Text, true},
		{"person", "person", Text, true},
		{"amount", "amount_cents", Money, true},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"description", "person"},
	Filters:     map[string]string{"month": "substr(date, 1, 7)", "person": "person"},
	DefaultSort: "-date,-id",
	Scope:       "kind = 'income' AND recurrence_id IS NULL",
	Fixed:       map[string]string{"kind": "'income'"},
}

var Bills = Resource{
	Table: "transactions",
	Cols: []Col{
		{"id", "id", Int, false},
		{"description", "description", Text, true},
		{"amount", "amount_cents", Money, true},
		{"due_date", "due_date", Text, true},
		{"paid", "paid_at", Stamp, true},
		{"category", "category", Text, true},
		{"created_at", "created_at", Text, false},
	},
	Search:  []string{"description"},
	Filters: map[string]string{"paid": "(paid_at IS NOT NULL)", "month": "substr(due_date, 1, 7)", "category": "category"},
	// Unpaid first, soonest due first.
	DefaultSort: "paid,due_date",
	Scope:       Bill,
	Fixed:       map[string]string{"kind": "'expense'", "method": "'boleto'"},
}

var FixedBills = Resource{
	Table: "recurrences",
	Cols: []Col{
		{"id", "id", Int, false},
		{"name", "description", Text, true},
		{"amount", "amount_cents", Money, true},
		{"due_day", "day", Int, true},
		{"method", "method", Text, true},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"description", "method"},
	Filters:     map[string]string{},
	DefaultSort: "due_day,name",
	Scope:       "kind = 'expense'",
	Fixed:       map[string]string{"kind": "'expense'"},
}

var Wishes = Resource{
	Table: "wishes",
	Cols: []Col{
		{"id", "id", Int, false},
		{"item", "item", Text, true},
		{"link", "link", Text, true},
		{"price", "price_cents", Money, true},
		{"bought", "bought", Bool, true},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"item"},
	Filters:     map[string]string{"month": "substr(created_at, 1, 7)"},
	DefaultSort: "bought,item",
	Scope:       "1 = 1",
}

// Pots are savings boxes ("cofrinho"); the balance is the sum of the money moved in and out.
var Pots = Resource{
	Table: "pots",
	Cols: []Col{
		{"id", "id", Int, false},
		{"name", "name", Text, true},
		{"target", "target_cents", Money, true},
		{"target_date", "target_date", Text, true},
		{"balance", "(SELECT COALESCE(SUM(amount_cents), 0) FROM transactions t WHERE t.pot_id = pots.id)", Money, false},
		{"created_at", "created_at", Text, false},
	},
	Search:      []string{"name"},
	Filters:     map[string]string{"id": "id"},
	DefaultSort: "name",
	Scope:       "1 = 1",
}
