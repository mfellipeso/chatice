package repository

import (
	"context"
	"database/sql"
	"errors"
)

// Amount is a sum in cents under a key (a person, a category).
type Amount struct {
	Key   string
	Cents int64
}

// RecurrenceDue is a fixed bill or monthly income in a month, and whether that month is marked.
type RecurrenceDue struct {
	ID     int64
	Income bool
	Day    int64
	Name   string
	Cents  int64
	Marked bool
}

// BillDue is a bill due in a month.
type BillDue struct {
	ID    int64
	Day   int64
	Name  string
	Cents int64
	Paid  bool
}

// CardDue is a card with its bill of a month.
type CardDue struct {
	ID         int64
	Name       string
	Last4      *string
	ClosingDay *int64
	DueDay     *int64
	LimitCents *int64
	BillCents  int64
	Paid       bool
	UsedCents  int64
}

// PaidRecurrences maps each recurrence marked in month to the amount that payment recorded.
func (h *Household) PaidRecurrences(ctx context.Context, month string) (map[int64]int64, error) {
	rows, err := h.db.QueryContext(ctx, "SELECT recurrence_id, amount_cents FROM transactions WHERE recurrence_id IS NOT NULL AND recurrence_month = ?", month)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	paid := map[int64]int64{}
	for rows.Next() {
		var id, cents int64
		if err := rows.Scan(&id, &cents); err != nil {
			return nil, err
		}
		paid[id] = cents
	}

	return paid, rows.Err()
}

// MarkRecurrence records (or removes) one month's entry of a fixed bill or monthly income. Marked
// this month it is dated today; another month on its due day, capped at 28 so it never spills
// into the next month.
func (h *Household) MarkRecurrence(ctx context.Context, id int64, month string, paid bool) error {
	query := "DELETE FROM transactions WHERE recurrence_id = ?1 AND recurrence_month = ?2"
	if paid {
		query = `INSERT OR IGNORE INTO transactions
			(kind, recurrence_id, recurrence_month, amount_cents, description, method, category, person, date, paid_at)
			SELECT kind, id, ?2, amount_cents, description, method, category, person,
				CASE WHEN ?2 = strftime('%Y-%m', 'now', 'localtime') THEN date('now', 'localtime')
					ELSE ?2 || '-' || printf('%02d', MIN(COALESCE(day, 1), 28)) END,
				date('now', 'localtime')
			FROM recurrences WHERE id = ?1`
	}
	_, err := h.db.ExecContext(ctx, query, id, month)

	return err
}

// MarkCard records (or removes) the payment of a card's bill of a month.
func (h *Household) MarkCard(ctx context.Context, id int64, month string, paid bool) error {
	query := "DELETE FROM card_bills WHERE card_id = ? AND month = ?"
	if paid {
		query = "INSERT OR IGNORE INTO card_bills (card_id, month) VALUES (?, ?)"
	}
	_, err := h.db.ExecContext(ctx, query, id, month)

	return err
}

// AddSaving records money moved into (positive) or out of (negative) a pot; date nil is today.
func (h *Household) AddSaving(ctx context.Context, potID, cents int64, description string, date *string) error {
	_, err := h.db.ExecContext(ctx, `INSERT INTO transactions (kind, pot_id, amount_cents, description, date, paid_at)
		VALUES ('saving', ?1, ?2, ?3, COALESCE(?4, date('now', 'localtime')), COALESCE(?4, date('now', 'localtime')))`,
		potID, cents, description, date)

	return err
}

// Categories are the ledger's categories in use, most used first.
func (h *Household) Categories(ctx context.Context) ([]string, error) {
	rows, err := h.db.QueryContext(ctx, `SELECT TRIM(category) c FROM transactions
		WHERE TRIM(COALESCE(category, '')) <> '' GROUP BY c ORDER BY COUNT(*) DESC, c`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []string{}
	for rows.Next() {
		var c string
		if err := rows.Scan(&c); err != nil {
			return nil, err
		}
		out = append(out, c)
	}

	return out, rows.Err()
}

// OpenList is the newest open shopping list, started when none is open.
func (h *Household) OpenList(ctx context.Context) (int64, error) {
	var id int64
	err := h.db.QueryRowContext(ctx, "SELECT id FROM shopping_lists WHERE done = 0 ORDER BY date DESC, id DESC LIMIT 1").Scan(&id)
	if !errors.Is(err, sql.ErrNoRows) {
		return id, err
	}
	result, err := h.db.ExecContext(ctx, "INSERT INTO shopping_lists DEFAULT VALUES")
	if err != nil {
		return 0, err
	}

	return result.LastInsertId()
}

// Retype switches a plain ledger entry between one_off, bill and income; it reports false for
// entries whose type comes from a card, a fixed bill or a pot. Leaving "bill" moves the due date
// into the date, so coming back restores it.
func (h *Household) Retype(ctx context.Context, id int64, to string) (bool, error) {
	result, err := h.db.ExecContext(ctx, `UPDATE transactions SET
		kind = CASE ?2 WHEN 'income' THEN 'income' ELSE 'expense' END,
		date = CASE WHEN ?2 = 'bill' THEN date ELSE COALESCE(due_date, date) END,
		due_date = CASE ?2 WHEN 'bill' THEN COALESCE(due_date, date) END,
		paid_at = CASE ?2 WHEN 'bill' THEN paid_at END
		WHERE id = ?1 AND card_id IS NULL AND recurrence_id IS NULL AND pot_id IS NULL`, id, to)
	if err != nil {
		return false, err
	}
	n, err := result.RowsAffected()

	return n > 0, err
}

// MonthTotals are a month's sums, in cents.
type MonthTotals struct {
	Incomes, Deposits                   int64
	Cards, Bills, Fixed, Spend, Savings int64
}

func (t MonthTotals) In() int64  { return t.Incomes + t.Deposits }
func (t MonthTotals) Out() int64 { return t.Cards + t.Bills + t.Fixed + t.Spend + t.Savings }

// MonthTotals sums month; index is its month index (domain.MonthIndex).
// ponytail: incomes and fixed bills have no history, so past months reuse today's values.
func (h *Household) MonthTotals(ctx context.Context, month string, index int64) (MonthTotals, error) {
	var t MonthTotals
	err := h.db.QueryRowContext(ctx, `SELECT
		(SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'income'),
		(SELECT COALESCE(SUM(amount_cents), 0) FROM transactions
			WHERE kind = 'income' AND recurrence_id IS NULL AND substr(date, 1, 7) = ?1),
		(SELECT COALESCE(SUM(`+CardBillOf+`), 0) FROM cards),
		(SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE `+Bill+` AND substr(due_date, 1, 7) = ?1),
		(SELECT COALESCE(SUM(amount_cents), 0) FROM recurrences WHERE kind = 'expense'),
		(SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE `+Spend+` AND substr(date, 1, 7) = ?1),
		(SELECT COALESCE(SUM(amount_cents), 0) FROM transactions WHERE kind = 'saving' AND substr(date, 1, 7) = ?1)`,
		month, index).Scan(&t.Incomes, &t.Deposits, &t.Cards, &t.Bills, &t.Fixed, &t.Spend, &t.Savings)

	return t, err
}

// RecurrencesDue are every monthly income and fixed bill, incomes first, marked for month.
func (h *Household) RecurrencesDue(ctx context.Context, month string) ([]RecurrenceDue, error) {
	rows, err := h.db.QueryContext(ctx, `SELECT id, kind = 'income', COALESCE(day, 1), description, amount_cents,
		EXISTS (SELECT 1 FROM transactions t WHERE t.recurrence_id = recurrences.id AND t.recurrence_month = ?1)
		FROM recurrences ORDER BY kind DESC, id`, month)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []RecurrenceDue
	for rows.Next() {
		var r RecurrenceDue
		if err := rows.Scan(&r.ID, &r.Income, &r.Day, &r.Name, &r.Cents, &r.Marked); err != nil {
			return nil, err
		}
		out = append(out, r)
	}

	return out, rows.Err()
}

// BillsDue are the bills due in month.
func (h *Household) BillsDue(ctx context.Context, month string) ([]BillDue, error) {
	rows, err := h.db.QueryContext(ctx, `SELECT id, CAST(substr(due_date, 9, 2) AS INTEGER), description, amount_cents, paid_at IS NOT NULL
		FROM transactions WHERE `+Bill+` AND substr(due_date, 1, 7) = ?1`, month)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []BillDue
	for rows.Next() {
		var b BillDue
		if err := rows.Scan(&b.ID, &b.Day, &b.Name, &b.Cents, &b.Paid); err != nil {
			return nil, err
		}
		out = append(out, b)
	}

	return out, rows.Err()
}

// CardsDue are the cards with their bill of month (index = its month index), by name.
func (h *Household) CardsDue(ctx context.Context, month string, index int64) ([]CardDue, error) {
	rows, err := h.db.QueryContext(ctx, `SELECT id, name, last4, closing_day, due_day, limit_cents, `+CardBillOf+`,
		EXISTS (SELECT 1 FROM card_bills b WHERE b.card_id = cards.id AND b.month = ?1), `+CardUsed+`
		FROM cards ORDER BY name`, month, index)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []CardDue
	for rows.Next() {
		var c CardDue
		if err := rows.Scan(&c.ID, &c.Name, &c.Last4, &c.ClosingDay, &c.DueDay, &c.LimitCents, &c.BillCents, &c.Paid, &c.UsedCents); err != nil {
			return nil, err
		}
		out = append(out, c)
	}

	return out, rows.Err()
}

func (h *Household) amounts(ctx context.Context, query, month string) ([]Amount, error) {
	rows, err := h.db.QueryContext(ctx, query, month)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []Amount
	for rows.Next() {
		var a Amount
		if err := rows.Scan(&a.Key, &a.Cents); err != nil {
			return nil, err
		}
		out = append(out, a)
	}

	return out, rows.Err()
}

// SpendingByCategory is every expense of month, biggest category first: day-to-day, bills (by
// due date), paid fixed bills and card purchases (whole amount, in the month they were bought).
func (h *Household) SpendingByCategory(ctx context.Context, month string) ([]Amount, error) {
	return h.amounts(ctx, `SELECT COALESCE(category, '-'), SUM(amount_cents) FROM transactions
		WHERE kind = 'expense' AND substr(COALESCE(due_date, date), 1, 7) = ?1
		GROUP BY 1 ORDER BY 2 DESC`, month)
}

// SharedPaidByPerson is the shared day-to-day spending each person paid in month.
func (h *Household) SharedPaidByPerson(ctx context.Context, month string) ([]Amount, error) {
	return h.amounts(ctx, `SELECT person, SUM(amount_cents) FROM transactions
		WHERE `+Spend+` AND substr(date, 1, 7) = ?1 AND shared = 1 AND person IS NOT NULL GROUP BY person`, month)
}

// IncomeByPerson is each person's monthly incomes plus their one-off money in that month.
func (h *Household) IncomeByPerson(ctx context.Context, month string) ([]Amount, error) {
	return h.amounts(ctx, `SELECT person, SUM(amount_cents) FROM (
			SELECT person, amount_cents FROM recurrences WHERE kind = 'income' AND ?1 = ?1
			UNION ALL
			SELECT person, amount_cents FROM transactions WHERE kind = 'income' AND substr(date, 1, 7) = ?1)
		WHERE person IS NOT NULL GROUP BY person`, month)
}
