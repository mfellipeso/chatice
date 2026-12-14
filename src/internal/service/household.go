// Package service holds the application's rules and orchestration, over the repositories.
// It knows nothing about HTTP or chat channels.
package service

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"math"
	"slices"
	"strings"
	"time"

	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
)

// Household is every household operation the tools expose.
type Household struct {
	repo *repository.Household
}

func NewHousehold(repo *repository.Household) *Household { return &Household{repo: repo} }

// fields are the set fields of a New* input, as Insert takes them.
func fields(v any) (map[string]any, error) {
	raw, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	var values map[string]any

	return values, json.Unmarshal(raw, &values)
}

// cleanCategory trims a category being written and refuses commas: list filters read a comma as
// "or" (category=food,home).
func cleanCategory(values map[string]any) error {
	c, ok := values["category"].(string)
	if !ok {
		return nil
	}
	if strings.Contains(c, ",") {
		return errors.New("category cannot contain a comma")
	}
	values["category"] = strings.TrimSpace(c)

	return nil
}

func (h *Household) insert(ctx context.Context, r *repository.Resource, v any) (domain.Row, error) {
	values, err := fields(v)
	if err != nil {
		return nil, err
	}
	if err := cleanCategory(values); err != nil {
		return nil, err
	}

	return h.repo.Insert(ctx, r, values)
}

// positive: purchases and money in only exist with an amount.
func positive(amount *float64) error {
	if amount == nil || *amount <= 0 {
		return errors.New("amount must be greater than zero")
	}

	return nil
}

func (h *Household) List(ctx context.Context, r *repository.Resource, q domain.ListQuery) (domain.Page, error) {
	return h.repo.List(ctx, r, q)
}

func (h *Household) Create(ctx context.Context, r *repository.Resource, v any) (domain.Row, error) {
	return h.insert(ctx, r, v)
}

func (h *Household) Update(ctx context.Context, r *repository.Resource, u domain.Update) (domain.Row, error) {
	if err := cleanCategory(u.Set); err != nil {
		return nil, err
	}

	return h.repo.Update(ctx, r, u)
}

func (h *Household) Delete(ctx context.Context, r *repository.Resource, id domain.ID) (domain.Deleted, error) {
	return domain.Deleted{Deleted: id.ID}, h.repo.Delete(ctx, r, id.ID)
}

func (h *Household) CreateCardCharge(ctx context.Context, c domain.NewCardCharge) (domain.Row, error) {
	if err := positive(c.Amount); err != nil {
		return nil, err
	}

	return h.insert(ctx, &repository.CardCharges, c)
}

func (h *Household) CreateDeposit(ctx context.Context, d domain.NewDeposit) (domain.Row, error) {
	if err := positive(d.Amount); err != nil {
		return nil, err
	}

	return h.insert(ctx, &repository.Deposits, d)
}

// CreateBill adds a bill, due today unless a due date is given.
func (h *Household) CreateBill(ctx context.Context, b domain.NewBill) (domain.Row, error) {
	if b.DueDate == nil {
		b.DueDate = new(domain.Today())
	}

	return h.insert(ctx, &repository.Bills, b)
}

// AddItem adds an item to the given list, or to the newest open list (starting one when none is open).
func (h *Household) AddItem(ctx context.Context, item domain.NewShoppingItem) (domain.Row, error) {
	if item.ListID == nil {
		id, err := h.repo.OpenList(ctx)
		if err != nil {
			return nil, err
		}
		item.ListID = &id
	}

	return h.insert(ctx, &repository.ShoppingItems, item)
}

// Categories lists the categories in use, most used first, so new entries reuse them.
func (h *Household) Categories(ctx context.Context, _ domain.NoInput) (domain.Categories, error) {
	names, err := h.repo.Categories(ctx)

	return domain.Categories{Data: names}, err
}

// Retypable are the types a ledger entry can switch between; the others come from its links.
var Retypable = []string{"one_off", "bill", "income"}

func checkType(t string) error {
	if !slices.Contains(Retypable, t) {
		return fmt.Errorf("type must be one_off, bill or income, not %s", t)
	}

	return nil
}

// CreateTransaction records a ledger entry; a type other than one_off is applied as a retype.
func (h *Household) CreateTransaction(ctx context.Context, t domain.NewTransaction) (domain.Row, error) {
	if t.Description == nil || strings.TrimSpace(*t.Description) == "" {
		return nil, errors.New("description is required")
	}
	// A bill can wait for its amount; anything else needs one, and never zero or less.
	if t.Amount != nil || t.DueDate == nil {
		if err := positive(t.Amount); err != nil {
			return nil, err
		}
	}
	kind := t.Type
	t.Type = nil
	if kind != nil && *kind != "one_off" {
		if err := checkType(*kind); err != nil {
			return nil, err
		}
	}
	row, err := h.insert(ctx, &repository.Transactions, t)
	if err != nil || kind == nil || *kind == "one_off" {
		return row, err
	}

	return h.UpdateTransaction(ctx, domain.Update{ID: row["id"].(int64), Set: map[string]any{"type": *kind}})
}

// UpdateTransaction changes a ledger entry; set.type (one_off, bill, income) switches its type.
// Card, fixed and piggy-bank entries keep theirs: they come from what they are linked to.
func (h *Household) UpdateTransaction(ctx context.Context, u domain.Update) (domain.Row, error) {
	if err := cleanCategory(u.Set); err != nil {
		return nil, err
	}
	if raw, ok := u.Set["type"]; ok {
		delete(u.Set, "type")
		t, _ := raw.(string)
		if err := checkType(t); err != nil {
			return nil, err
		}
		ok, err := h.repo.Retype(ctx, u.ID, t)
		if err != nil {
			return nil, err
		}
		if !ok {
			return nil, fmt.Errorf("transaction %d cannot change its type", u.ID)
		}
	}
	if len(u.Set) == 0 {
		return h.repo.Get(ctx, &repository.Transactions, u.ID)
	}

	return h.repo.Update(ctx, &repository.Transactions, u)
}

// monthOr is the given month, validated, or this month.
func monthOr(m *string) (string, error) {
	if m == nil {
		return domain.ThisMonth(), nil
	}

	return *m, domain.ValidMonth(*m)
}

// ListMarked lists fixed bills or monthly incomes with paid (received), paid_amount (what that
// payment was) and month on each row; the month defaults to this one.
func (h *Household) ListMarked(ctx context.Context, r *repository.Resource, q domain.ListQuery) (domain.Page, error) {
	m, err := monthOr(q.Month)
	if err != nil {
		return domain.Page{}, err
	}
	q.Month = nil
	page, err := h.repo.List(ctx, r, q)
	if err != nil {
		return domain.Page{}, err
	}
	paid, err := h.repo.PaidRecurrences(ctx, m)
	if err != nil {
		return domain.Page{}, err
	}
	for _, row := range page.Data {
		cents, ok := paid[row["id"].(int64)]
		row["paid"], row["paid_amount"], row["month"] = ok, nil, m
		if ok {
			row["paid_amount"] = domain.BRL(cents)
		}
	}

	return page, nil
}

// PayMonth marks (or unmarks) one month of a fixed bill paid or of a monthly income received.
func (h *Household) PayMonth(ctx context.Context, p domain.MonthPayment) (domain.MonthPayment, error) {
	if err := domain.ValidMonth(p.Month); err != nil {
		return p, err
	}

	return p, h.repo.MarkRecurrence(ctx, p.ID, p.Month, p.Paid)
}

// PayCard marks (or unmarks) a card's bill of a month (YYYY-MM of the closing) as paid.
func (h *Household) PayCard(ctx context.Context, p domain.MonthPayment) (domain.MonthPayment, error) {
	if err := domain.ValidMonth(p.Month); err != nil {
		return p, err
	}

	return p, h.repo.MarkCard(ctx, p.ID, p.Month, p.Paid)
}

// MovePot puts money in (positive) or takes it out (negative) of a pot and returns the pot.
func (h *Household) MovePot(ctx context.Context, m domain.PotMove) (domain.Row, error) {
	amount := domain.Cents(m.Amount)
	if amount == 0 {
		return nil, errors.New("amount must not be zero")
	}
	pot, err := h.repo.Get(ctx, &repository.Pots, m.PotID)
	if err != nil {
		return nil, err
	}
	balance := domain.Cents(pot["balance"].(float64))
	name, _ := pot["name"].(string)
	if balance+amount < 0 {
		return nil, fmt.Errorf("only %.2f saved in %s: %w", domain.BRL(balance), name, domain.ErrNotEnough)
	}
	description := name
	if m.Description != nil {
		description = *m.Description
	}
	if err := h.repo.AddSaving(ctx, m.PotID, amount, description, m.Date); err != nil {
		return nil, err
	}
	pot["balance"] = domain.BRL(balance + amount)

	return pot, nil
}

// Overview is one month at a glance (default this month).
func (h *Household) Overview(ctx context.Context, month *string) (domain.Overview, error) {
	now := domain.ThisMonth()
	m, err := monthOr(month)
	if err != nil {
		return domain.Overview{}, err
	}
	today := time.Now().Day()
	status := func(paid bool, day int64) string {
		switch {
		case paid:
			return "paid"
		case m < now || (m == now && day < int64(today)):
			return "late"
		}

		return "open"
	}

	o := domain.Overview{Month: m, Agenda: []domain.Due{}, Cards: []domain.CardBill{}}
	if m == now {
		o.Today = &today
	}
	index := domain.MonthIndex(m)
	var t repository.MonthTotals
	for i := index - 5; i <= index; i++ {
		if t, err = h.repo.MonthTotals(ctx, domain.MonthName(i), i); err != nil {
			return o, err
		}
		o.History = append(o.History, domain.MonthFlow{Month: domain.MonthName(i), MoneyIn: domain.BRL(t.In()), MoneyOut: domain.BRL(t.Out())})
	}

	recurrences, err := h.repo.RecurrencesDue(ctx, m)
	if err != nil {
		return o, err
	}
	for _, r := range recurrences {
		due := domain.Due{Day: r.Day, Kind: "fixed", Name: r.Name, Amount: domain.BRL(r.Cents), ID: r.ID, Status: status(r.Marked, r.Day)}
		if r.Income {
			due.Kind, due.Status = "income", "to_receive"
			if r.Marked {
				due.Status = "received"
			}
		}
		o.Agenda = append(o.Agenda, due)
	}
	bills, err := h.repo.BillsDue(ctx, m)
	if err != nil {
		return o, err
	}
	for _, b := range bills {
		o.Agenda = append(o.Agenda, domain.Due{Day: b.Day, Kind: "bill", Name: b.Name, Amount: domain.BRL(b.Cents), ID: b.ID, Status: status(b.Paid, b.Day)})
	}
	cards, err := h.repo.CardsDue(ctx, m, index)
	if err != nil {
		return o, err
	}
	for _, c := range cards {
		if c.BillCents > 0 {
			day := cmp.Or(deref(c.DueDay), deref(c.ClosingDay), 1)
			o.Agenda = append(o.Agenda, domain.Due{Day: day, Kind: "card", Name: c.Name, Amount: domain.BRL(c.BillCents), ID: c.ID, Status: status(c.Paid, day)})
		}
		card := domain.CardBill{ID: c.ID, Name: c.Name, Last4: c.Last4, ClosingDay: c.ClosingDay, DueDay: c.DueDay,
			Bill: domain.BRL(c.BillCents), Used: domain.BRL(c.UsedCents)}
		if c.LimitCents != nil {
			card.Limit = new(domain.BRL(*c.LimitCents))
		}
		o.Cards = append(o.Cards, card)
	}
	slices.SortStableFunc(o.Agenda, func(a, b domain.Due) int {
		return cmp.Or(cmp.Compare(a.Day, b.Day), strings.Compare(a.Name, b.Name))
	})

	paidOut, received := t.Spend+t.Savings, t.Deposits
	for _, d := range o.Agenda {
		switch d.Status {
		case "paid":
			paidOut += domain.Cents(d.Amount)
		case "received":
			received += domain.Cents(d.Amount)
		}
	}
	pots, err := h.repo.List(ctx, &repository.Pots, domain.ListQuery{PerPage: new(int64(100))})
	if err != nil {
		return o, err
	}
	o.Pots = pots.Data
	o.Income = domain.MoneyIn{Expected: domain.BRL(t.Incomes), Deposits: domain.BRL(t.Deposits), MoneyIn: domain.BRL(t.In()), Received: domain.BRL(received)}
	o.Out = domain.MoneyOut{Cards: domain.BRL(t.Cards), Bills: domain.BRL(t.Bills), Fixed: domain.BRL(t.Fixed),
		Spend: domain.BRL(t.Spend), Savings: domain.BRL(t.Savings), Total: domain.BRL(t.Out())}
	o.PaidOut = domain.BRL(paidOut)
	o.Spare = domain.BRL(t.In() - t.Out())

	return o, nil
}

func deref[T any](p *T) T {
	var zero T
	if p == nil {
		return zero
	}

	return *p
}

// Balance is a month's money in (incomes marked received + deposits) minus what left.
func (h *Household) Balance(ctx context.Context, month *string) (domain.Balance, error) {
	o, err := h.Overview(ctx, month)
	if err != nil {
		return domain.Balance{}, err
	}
	moneyIn, deposits := domain.Cents(o.Income.Received), domain.Cents(o.Income.Deposits)
	received := moneyIn - deposits
	// What actually left: spending plus every bill, fixed bill and card bill already paid,
	// without what went into the piggy bank.
	spent := domain.Cents(o.PaidOut) - domain.Cents(o.Out.Savings)

	return domain.Balance{
		Month:          o.Month,
		IncomeReceived: domain.BRL(received),
		ToReceive:      domain.BRL(domain.Cents(o.Income.Expected) - received),
		Deposits:       o.Income.Deposits,
		MoneyIn:        domain.BRL(moneyIn),
		Spent:          domain.BRL(spent),
		Balance:        domain.BRL(moneyIn - spent),
	}, nil
}

// Report is a month's totals by category and the income-proportional split of shared expenses.
func (h *Household) Report(ctx context.Context, q domain.ReportQuery) (domain.Report, error) {
	r := domain.Report{Month: q.Month, ByCategory: []domain.CategoryTotal{}, Split: []domain.Share{}}
	if err := domain.ValidMonth(q.Month); err != nil {
		return r, err
	}
	byCategory, err := h.repo.SpendingByCategory(ctx, q.Month)
	if err != nil {
		return r, err
	}
	paid, err := h.repo.SharedPaidByPerson(ctx, q.Month)
	if err != nil {
		return r, err
	}
	incomes, err := h.repo.IncomeByPerson(ctx, q.Month)
	if err != nil {
		return r, err
	}

	var total int64
	for _, a := range byCategory {
		total += a.Cents
		r.ByCategory = append(r.ByCategory, domain.CategoryTotal{Category: a.Key, Total: domain.BRL(a.Cents)})
	}
	shared, income := byKey(paid), byKey(incomes)
	sharedTotal, incomeTotal := sum(shared), sum(income)
	// Everyone with an income or a shared payment takes part; no incomes means an equal split.
	people := slices.Sorted(maps.Keys(merge(shared, income)))
	for _, p := range people {
		share := 1 / float64(len(people))
		if incomeTotal > 0 {
			share = float64(income[p]) / float64(incomeTotal)
		}
		should := int64(math.Round(float64(sharedTotal) * share))
		r.Split = append(r.Split, domain.Share{Person: p, Income: domain.BRL(income[p]), Share: math.Round(share*10000) / 10000,
			ShouldPay: domain.BRL(should), Paid: domain.BRL(shared[p]), Balance: domain.BRL(shared[p] - should)})
	}
	r.Total, r.SharedTotal = domain.BRL(total), domain.BRL(sharedTotal)

	return r, nil
}

func byKey(amounts []repository.Amount) map[string]int64 {
	m := map[string]int64{}
	for _, a := range amounts {
		m[a.Key] = a.Cents
	}

	return m
}

func sum(m map[string]int64) (total int64) {
	for _, v := range m {
		total += v
	}

	return total
}

func merge(a, b map[string]int64) map[string]int64 {
	out := maps.Clone(a)
	maps.Copy(out, b)

	return out
}
