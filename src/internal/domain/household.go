// Package domain holds the types every layer and adapter speaks: tool inputs and outputs.
// No I/O here.
package domain

import "math"

// Row is one record as the tools expose it: public field names, BRL decimals, booleans.
type Row = map[string]any

// Page is a list response.
type Page struct {
	Data    []Row `json:"data"`
	Page    int64 `json:"page"`
	PerPage int64 `json:"per_page"`
	Total   int64 `json:"total"`
}

// Cents converts BRL to integer cents.
func Cents(brl float64) int64 { return int64(math.Round(brl * 100)) }

// BRL converts integer cents to BRL.
func BRL(cents int64) float64 { return float64(cents) / 100 }

// ListQuery is the query model shared by every *_list tool.
type ListQuery struct {
	Search   *string `json:"search,omitempty" jsonschema:"Case-insensitive text search over the resource's text columns."`
	Fields   *string `json:"fields,omitempty" jsonschema:"Comma-separated fields to return, e.g. \"id,amount\". Defaults to all."`
	Page     *int64  `json:"page,omitempty" jsonschema:"1-based page number. Default 1."`
	PerPage  *int64  `json:"per_page,omitempty" jsonschema:"Page size, 1..=100. Default 20."`
	Sort     *string `json:"sort,omitempty" jsonschema:"Comma-separated fields to sort by; prefix with '-' for descending, e.g. \"-status,item\"."`
	Month    *string `json:"month,omitempty" jsonschema:"Filter by month, format YYYY-MM."`
	Person   *string `json:"person,omitempty" jsonschema:"Filter by person; several comma-separated."`
	Category *string `json:"category,omitempty" jsonschema:"Filter by category; several comma-separated, e.g. \"food,home\"."`
	Done     *bool   `json:"done,omitempty" jsonschema:"Filter by done flag (shopping lists)."`
	Status   *string `json:"status,omitempty" jsonschema:"Filter by item status: pending, bought or ignored (shopping items); several comma-separated."`
	ListID   *int64  `json:"list_id,omitempty" jsonschema:"Filter by shopping list id (shopping items)."`
	ID       *int64  `json:"id,omitempty" jsonschema:"Filter by id (shopping lists, cards, pots), to read one."`
	CardID   *int64  `json:"card_id,omitempty" jsonschema:"Filter by card id (card charges)."`
	Paid     *bool   `json:"paid,omitempty" jsonschema:"Filter by paid flag (bills)."`
	Type     *string `json:"type,omitempty" jsonschema:"Filter the ledger (transactions) by type: one_off, bill, fixed, card, installments, income, saving; several comma-separated."`
}

type NewExpense struct {
	Amount      float64 `json:"amount" jsonschema:"Amount in BRL, e.g. 23.90."`
	Description string  `json:"description" jsonschema:"What was bought."`
	Category    string  `json:"category" jsonschema:"Category, e.g. groceries, rent, utilities, delivery, transport, health, leisure."`
	Person      string  `json:"person" jsonschema:"Who paid."`
	Date        *string `json:"date,omitempty" jsonschema:"YYYY-MM-DD. Defaults to today."`
	Shared      *bool   `json:"shared,omitempty" jsonschema:"Whether the expense is split by the household. Default true."`
}

type NewShoppingList struct {
	Name *string `json:"name,omitempty" jsonschema:"Optional name, e.g. the store."`
	Date *string `json:"date,omitempty" jsonschema:"YYYY-MM-DD. Defaults to today."`
}

type NewShoppingItem struct {
	Item   string   `json:"item" jsonschema:"Item that is missing at home."`
	Qty    *string  `json:"qty,omitempty" jsonschema:"Optional quantity, e.g. \"2 kg\"."`
	ListID *int64   `json:"list_id,omitempty" jsonschema:"List to add to. Defaults to the newest open list; a new list starts when none is open."`
	Price  *float64 `json:"price,omitempty" jsonschema:"Price in BRL, when known."`
}

type NewCard struct {
	Name        string   `json:"name" jsonschema:"Card name, e.g. the bank."`
	Last4       *string  `json:"last4,omitempty" jsonschema:"Last four digits."`
	ClosingDay  *int64   `json:"closing_day,omitempty" jsonschema:"Day of the month the bill closes; purchases on or after it go to the next bill."`
	DueDay      *int64   `json:"due_day,omitempty" jsonschema:"Day of the month the bill is due."`
	CreditLimit *float64 `json:"credit_limit,omitempty" jsonschema:"Credit limit in BRL."`
}

type NewCardCharge struct {
	CardID       int64    `json:"card_id"`
	Description  string   `json:"description" jsonschema:"What was bought."`
	Amount       *float64 `json:"amount,omitempty" jsonschema:"Total amount in BRL (all installments together)."`
	Installments *int64   `json:"installments,omitempty" jsonschema:"Number of installments. Default 1."`
	Date         *string  `json:"date,omitempty" jsonschema:"Purchase date, YYYY-MM-DD. Defaults to today."`
	Category     *string  `json:"category,omitempty" jsonschema:"Category, e.g. \"clothes\"."`
}

type NewIncomeSource struct {
	Name   string   `json:"name" jsonschema:"What the income is, e.g. \"Salary\"."`
	Person *string  `json:"person,omitempty" jsonschema:"Who receives it."`
	Amount *float64 `json:"amount,omitempty" jsonschema:"Monthly amount in BRL."`
	PayDay *int64   `json:"pay_day,omitempty" jsonschema:"Day of the month it is paid (1-31)."`
}

type NewDeposit struct {
	Description string   `json:"description" jsonschema:"Where the money came from, e.g. \"freelance\"."`
	Amount      *float64 `json:"amount,omitempty" jsonschema:"Amount in BRL."`
	Person      *string  `json:"person,omitempty" jsonschema:"Who received it."`
	Date        *string  `json:"date,omitempty" jsonschema:"YYYY-MM-DD. Defaults to today."`
}

// Categories are the names in use, most used first.
type Categories struct {
	Data []string `json:"data"`
}

// NoInput is the input of a tool that takes none.
type NoInput struct{}

type MonthQuery struct {
	Month *string `json:"month,omitempty" jsonschema:"YYYY-MM. Defaults to the current month."`
}

type MonthPayment struct {
	ID    int64  `json:"id" jsonschema:"Fixed bill, income or card id."`
	Month string `json:"month" jsonschema:"YYYY-MM."`
	Paid  bool   `json:"paid" jsonschema:"true marks the month paid, false unmarks it."`
}

type NewBill struct {
	Description string   `json:"description" jsonschema:"What the bill is, e.g. \"Water\"."`
	Amount      *float64 `json:"amount,omitempty" jsonschema:"Amount in BRL."`
	DueDate     *string  `json:"due_date,omitempty" jsonschema:"Due date, YYYY-MM-DD."`
	Category    *string  `json:"category,omitempty" jsonschema:"Category, e.g. \"home\"."`
}

type NewFixedBill struct {
	Name   string   `json:"name" jsonschema:"What it is, e.g. \"Internet\"."`
	Amount *float64 `json:"amount,omitempty" jsonschema:"Monthly amount in BRL."`
	DueDay *int64   `json:"due_day,omitempty" jsonschema:"Day of the month it is due."`
	Method *string  `json:"method,omitempty" jsonschema:"How it is paid, e.g. \"pix\"."`
}

type NewWish struct {
	Item  string   `json:"item" jsonschema:"What is wanted, e.g. \"TV\"."`
	Link  *string  `json:"link,omitempty" jsonschema:"Where it was seen."`
	Price *float64 `json:"price,omitempty" jsonschema:"Price seen, in BRL."`
}

type NewTransaction struct {
	Description *string  `json:"description,omitempty" jsonschema:"What it is, e.g. \"Pharmacy\". Required."`
	Amount      *float64 `json:"amount,omitempty" jsonschema:"Amount in BRL, greater than zero. Required, except for a bill (with due_date) whose amount is not known yet."`
	Date        *string  `json:"date,omitempty" jsonschema:"YYYY-MM-DD. Defaults to today."`
	DueDate     *string  `json:"due_date,omitempty" jsonschema:"Due date YYYY-MM-DD: makes it a bill (boleto) to pay."`
	Category    *string  `json:"category,omitempty"`
	Person      *string  `json:"person,omitempty" jsonschema:"Who paid."`
	Method      *string  `json:"method,omitempty" jsonschema:"pix, boleto, debit, cash, ..."`
	Type        *string  `json:"type,omitempty" jsonschema:"one_off (default), bill or income."`
}

type NewPot struct {
	Name       string   `json:"name" jsonschema:"e.g. \"Cofrinho\", \"Viagem\"."`
	Target     *float64 `json:"target,omitempty" jsonschema:"Goal in BRL."`
	TargetDate *string  `json:"target_date,omitempty" jsonschema:"Goal date YYYY-MM-DD."`
}

type PotMove struct {
	PotID       int64   `json:"pot_id"`
	Amount      float64 `json:"amount" jsonschema:"BRL; positive puts money in the pot, negative takes it out."`
	Date        *string `json:"date,omitempty" jsonschema:"YYYY-MM-DD. Defaults to today."`
	Description *string `json:"description,omitempty" jsonschema:"Why, e.g. \"sobra de dezembro\"."`
}

type Update struct {
	ID  int64          `json:"id"`
	Set map[string]any `json:"set" jsonschema:"Fields to change, e.g. {\"done\": true}."`
}

type ID struct {
	ID int64 `json:"id"`
}

type ReportQuery struct {
	Month string `json:"month" jsonschema:"YYYY-MM."`
}
