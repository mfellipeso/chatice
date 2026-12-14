package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"time"

	"github.com/google/jsonschema-go/jsonschema"

	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
)

// Guide is how to use the tools well: the MCP server instructions and part of the agent's
// system prompt, so every client follows the same rules.
const Guide = `Chatice manages a couple's household finances: expenses, shopping lists, monthly incomes, how shared bills split in proportion to income, and the piggy bank (cofrinho).

Reading data:
- expenses_list, shopping_lists_list, shopping_items_list, cards_list, card_charges_list, income_sources_list, deposits_list, bills_list, fixed_bills_list, wishes_list, transactions_list and pots_list share one query model: search (text), fields (comma-separated), page, per_page (max 100), sort (prefix '-' for descending) plus filters (month YYYY-MM, person, category; done and id for lists; list_id and status for items). Text filters take several values comma-separated (category=food,home means either). Responses are {data, page, per_page, total}.
- Shopping is two tables: shopping lists (date, optional name, done, with items/bought counts and the bought total) and the items of each list (item, qty, status pending/bought/ignored, price). What is missing at home = shopping_items_list with status=pending.
- transactions_list is the whole ledger: every expense, bill, card purchase, paid fixed bill, one-off income and piggy-bank move, each with a type (one_off, bill, fixed, card, installments, income, saving); filter with type=... and month. expenses, bills, deposits and card_charges are views of it for creating and fixing entries; transactions_create / transactions_update / transactions_delete work on any entry.
- categories_list gives the categories already in use, most used first: reuse one of them instead of inventing a near-duplicate.
- report gives a month's totals by category and the income-proportional split of shared expenses (should_pay, paid, balance per person).

Changing data:
- expenses_create records an expense; amounts are in BRL (23.90, not cents). Expenses are shared by default; set shared=false only for clearly personal ones.
- shopping_items_create adds a missing item; it goes to the newest open list (a new list starts when none is open), so do not create lists for single items. shopping_lists_create starts a list only when asked (e.g. a trip to a store).
- When an item is bought, shopping_items_update with set={status: "bought"}, plus price when given (and record the expense with expenses_create). When it is no longer needed, set={status: "ignored"} instead of deleting it.
- When a shopping trip is finished, shopping_lists_update with set={done: true}.
- Credit cards: cards_list gives each card's current bill (bill), what is committed on the limit (used) and what is left (available). card_charges are purchases on a card: total amount, number of installments and date; installment says which installment the current bill holds (above installments = paid off). Record a purchase with card_charges_create using the total amount and the number of installments, never one charge per installment. Register a card with cards_create (name, last4, closing_day, due_day, credit_limit); fix mistakes with cards_update / cards_delete and card_charges_update / card_charges_delete after listing to find the id.
- Balance: income_sources are the monthly incomes (name, person, amount, pay_day); deposits are one-off money in (description, amount, date), e.g. a freelance payment or a gift. incomes count as money in only once marked received for the month with incomes_receive {id, month, paid: true}. balance gives the month's money in (incomes marked received + deposits), what is still to receive, the spending and the balance. Manage them with income_sources_create / income_sources_update / income_sources_delete and deposits_create / deposits_update / deposits_delete; list them with income_sources_list and deposits_list.
- Piggy bank (cofrinho): pots are savings boxes with an optional target; pots_list shows each balance. pots_move puts money in (positive amount) or takes it out (negative), e.g. the month's leftover. Saving is not spending, but it leaves the month's money. Create one with pots_create when asked; pots_update / pots_delete fix or remove one.
- Card bills: cards_pay marks (paid=true) or unmarks a card's bill of a month (YYYY-MM of the closing) as paid.
- overview gives one month at a glance: money in, what goes out (card bills, bills, fixed bills, spending), the expected spare money, the agenda of due days and paydays with their status, each card's bill and the last 6 months. Use it for questions like how the month is going.
- Bills (boletos) are one-off bills to pay this month (description, amount, due_date); mark them paid with bills_update set={paid: true}. Fixed bills are monthly bills paid outside a card, e.g. internet by pix (name, amount, due_day, method); fixed_bills_list gives paid for a month (default the current one; filter month=YYYY-MM), and fixed_bills_pay {id, month, paid: true} marks a month paid. Use bills_create / bills_delete / bills_list and fixed_bills_create / fixed_bills_update / fixed_bills_delete / fixed_bills_list. Every list with dates also filters by month=YYYY-MM.
- Wishes are things someone wants to buy (item, link, price seen): wishes_create, wishes_list, wishes_update (bought=true when bought), wishes_delete.
- To change or delete something (expenses_update, expenses_delete, shopping_items_update, shopping_items_delete, shopping_lists_update, shopping_lists_delete), list first to find its id. Never guess ids.
- Store names and descriptions exactly as the user wrote them; never translate data.
- Never invent numbers, items or ids: read them with the tools.`

// ErrUnknownTool: no tool has that name.
var ErrUnknownTool = errors.New("unknown tool")

// Spec is one tool: its name, what it does and the JSON schema of its input.
type Spec struct {
	Name        string
	Description string
	Schema      *jsonschema.Schema
	resolved    *jsonschema.Resolved
	run         func(context.Context, json.RawMessage) (any, error)
}

// Tools is the single operation registry: the web, the agent and MCP all go through Call, so
// inputs and outputs are identical everywhere.
type Tools struct {
	specs []Spec
}

func (t *Tools) Specs() []Spec { return t.specs }

func spec[T, R any](name, description string, run func(context.Context, T) (R, error)) Spec {
	schema, err := jsonschema.For[T](nil)
	if err != nil {
		panic(fmt.Sprintf("%s: %v", name, err))
	}
	// Lenient: unknown keys are ignored, not refused.
	schema.AdditionalProperties = nil
	resolved, err := schema.Resolve(nil)
	if err != nil {
		panic(fmt.Sprintf("%s: %v", name, err))
	}

	return Spec{Name: name, Description: description, Schema: schema, resolved: resolved,
		run: func(ctx context.Context, raw json.RawMessage) (any, error) {
			var input T
			if err := json.Unmarshal(raw, &input); err != nil {
				return nil, fmt.Errorf("invalid arguments: %w", err)
			}

			return run(ctx, input)
		}}
}

func create[T any](h *Household, r *repository.Resource) func(context.Context, T) (domain.Row, error) {
	return func(ctx context.Context, v T) (domain.Row, error) { return h.Create(ctx, r, v) }
}

func marked(h *Household, r *repository.Resource) func(context.Context, domain.ListQuery) (domain.Page, error) {
	return func(ctx context.Context, q domain.ListQuery) (domain.Page, error) { return h.ListMarked(ctx, r, q) }
}

func monthly[R any](f func(context.Context, *string) (R, error)) func(context.Context, domain.MonthQuery) (R, error) {
	return func(ctx context.Context, q domain.MonthQuery) (R, error) { return f(ctx, q.Month) }
}

func change(h *Household, r *repository.Resource) func(context.Context, domain.Update) (domain.Row, error) {
	return func(ctx context.Context, u domain.Update) (domain.Row, error) { return h.Update(ctx, r, u) }
}

func remove(h *Household, r *repository.Resource) func(context.Context, domain.ID) (domain.Deleted, error) {
	return func(ctx context.Context, id domain.ID) (domain.Deleted, error) { return h.Delete(ctx, r, id) }
}

func list(h *Household, r *repository.Resource) func(context.Context, domain.ListQuery) (domain.Page, error) {
	return func(ctx context.Context, q domain.ListQuery) (domain.Page, error) { return h.List(ctx, r, q) }
}

func NewTools(h *Household) *Tools {
	return &Tools{specs: []Spec{
		spec("expenses_list", "List expenses with search, filters, field selection and pagination.", list(h, &repository.Expenses)),
		spec("expenses_create", "Record an expense.", create[domain.NewExpense](h, &repository.Expenses)),
		spec("expenses_update", "Change fields of an expense by id.", change(h, &repository.Expenses)),
		spec("expenses_delete", "Delete an expense by id.", remove(h, &repository.Expenses)),
		spec("shopping_lists_list", "List shopping lists (newest first) with item counts and the bought total.", list(h, &repository.ShoppingLists)),
		spec("shopping_lists_create", "Start a shopping list.", create[domain.NewShoppingList](h, &repository.ShoppingLists)),
		spec("shopping_lists_update", "Change a shopping list by id, e.g. set done=true when the trip is finished.", change(h, &repository.ShoppingLists)),
		spec("shopping_lists_delete", "Delete a shopping list and its items by id.", remove(h, &repository.ShoppingLists)),
		spec("shopping_items_list", "List shopping items. Use status=pending for what is missing.", list(h, &repository.ShoppingItems)),
		spec("shopping_items_create", "Add a missing item; it goes to the newest open shopping list.", h.AddItem),
		spec("shopping_items_update", "Change a shopping item by id: status pending/bought/ignored, price, qty, list_id.", change(h, &repository.ShoppingItems)),
		spec("shopping_items_delete", "Remove a shopping item by id.", remove(h, &repository.ShoppingItems)),
		spec("cards_list", "List credit cards with the current bill, used limit and available limit.", list(h, &repository.Cards)),
		spec("cards_create", "Register a credit card.", create[domain.NewCard](h, &repository.Cards)),
		spec("cards_update", "Change a credit card by id.", change(h, &repository.Cards)),
		spec("cards_delete", "Delete a credit card and its charges by id.", remove(h, &repository.Cards)),
		spec("cards_pay", "Mark (paid=true) or unmark a card's bill of a month (YYYY-MM) as paid.", h.PayCard),
		spec("card_charges_list", "List purchases on cards (filter card_id) with the current installment.", list(h, &repository.CardCharges)),
		spec("card_charges_create", "Record a card purchase: total amount and number of installments.", h.CreateCardCharge),
		spec("card_charges_update", "Change a card purchase by id.", change(h, &repository.CardCharges)),
		spec("card_charges_delete", "Delete a card purchase by id.", remove(h, &repository.CardCharges)),
		spec("income_sources_list", "List the monthly incomes with their pay day and paid (received) for a month (default this one; filter month=YYYY-MM).", marked(h, &repository.IncomeSources)),
		spec("income_sources_create", "Register a monthly income: name, person, amount and pay day.", create[domain.NewIncomeSource](h, &repository.IncomeSources)),
		spec("income_sources_update", "Change a monthly income by id.", change(h, &repository.IncomeSources)),
		spec("income_sources_delete", "Delete a monthly income by id.", remove(h, &repository.IncomeSources)),
		spec("incomes_receive", "Mark (paid=true) or unmark a monthly income as received for a month (YYYY-MM).", h.PayMonth),
		spec("deposits_list", "List one-off money in, newest first.", list(h, &repository.Deposits)),
		spec("deposits_create", "Record one-off money in (not a monthly income).", h.CreateDeposit),
		spec("deposits_update", "Change a deposit by id.", change(h, &repository.Deposits)),
		spec("deposits_delete", "Delete a deposit by id.", remove(h, &repository.Deposits)),
		spec("balance", "This month's balance: incomes already paid, deposits, still to receive, spending.", monthly(h.Balance)),
		spec("overview", "One month at a glance (default this month): money in, cards/bills/fixed/spending out, spare, agenda of due days, cards, last 6 months.", monthly(h.Overview)),
		spec("bills_list", "List bills (boletos), unpaid first by due date; filter paid, month.", list(h, &repository.Bills)),
		spec("bills_create", "Add a bill to pay: description, amount, due date.", h.CreateBill),
		spec("bills_update", "Change a bill by id, e.g. set paid=true.", change(h, &repository.Bills)),
		spec("bills_delete", "Delete a bill by id.", remove(h, &repository.Bills)),
		spec("fixed_bills_list", "List monthly fixed bills paid outside a card, with whether this month is paid.", marked(h, &repository.FixedBills)),
		spec("fixed_bills_create", "Register a monthly fixed bill: name, amount, due day, payment method.", create[domain.NewFixedBill](h, &repository.FixedBills)),
		spec("fixed_bills_update", "Change a fixed bill by id.", change(h, &repository.FixedBills)),
		spec("fixed_bills_pay", "Mark (paid=true) or unmark a fixed bill as paid for a month (YYYY-MM).", h.PayMonth),
		spec("fixed_bills_delete", "Delete a fixed bill by id.", remove(h, &repository.FixedBills)),
		spec("wishes_list", "List the wish list: item, link, price seen, bought.", list(h, &repository.Wishes)),
		spec("wishes_create", "Add something to the wish list.", create[domain.NewWish](h, &repository.Wishes)),
		spec("wishes_update", "Change a wish by id, e.g. set bought=true.", change(h, &repository.Wishes)),
		spec("wishes_delete", "Delete a wish by id.", remove(h, &repository.Wishes)),
		spec("transactions_list", "List the ledger: every entry with its type (one_off, bill, fixed, card, installments, income, saving); filter type, month, person, category, card_id, paid.", list(h, &repository.Transactions)),
		spec("transactions_create", "Add an expense to the ledger: description and amount; with a due_date it is a bill to pay (its amount can come later).", h.CreateTransaction),
		spec("transactions_update", "Change a ledger entry by id; set.type (one_off, bill, income) switches what it is.", h.UpdateTransaction),
		spec("transactions_delete", "Delete a ledger entry by id.", remove(h, &repository.Transactions)),
		spec("pots_list", "List piggy banks (cofrinhos) with balance and target.", list(h, &repository.Pots)),
		spec("pots_create", "Create a piggy bank (cofrinho).", create[domain.NewPot](h, &repository.Pots)),
		spec("pots_update", "Change a piggy bank by id.", change(h, &repository.Pots)),
		spec("pots_delete", "Delete a piggy bank and its moves.", remove(h, &repository.Pots)),
		spec("pots_move", "Put money in a piggy bank (positive amount) or take it out (negative).", h.MovePot),
		spec("categories_list", "List the categories in use, most used first.", h.Categories),
		spec("report", "Monthly report: totals by category and person, and how shared expenses split by income.", h.Report),
	}}
}

// Call runs a tool and logs it (name, args, outcome, duration). Every adapter goes through here.
func (t *Tools) Call(ctx context.Context, name string, input json.RawMessage) (any, error) {
	start := time.Now()
	result, err := t.dispatch(ctx, name, input)
	ms := time.Since(start).Milliseconds()
	if err != nil {
		slog.WarnContext(ctx, "tool call", "tool", name, "args", string(input), "outcome", "error", "error", err.Error(), "ms", ms)
	} else {
		slog.InfoContext(ctx, "tool call", "tool", name, "args", string(input), "outcome", "ok", "ms", ms)
	}

	return result, err
}

func (t *Tools) dispatch(ctx context.Context, name string, input json.RawMessage) (any, error) {
	if len(input) == 0 {
		input = json.RawMessage("{}")
	}
	for _, s := range t.specs {
		if s.Name != name {
			continue
		}
		var v any
		if err := json.Unmarshal(input, &v); err != nil {
			return nil, fmt.Errorf("invalid arguments: %w", err)
		}
		if err := s.resolved.Validate(v); err != nil {
			return nil, fmt.Errorf("invalid arguments: %w", err)
		}

		return s.run(ctx, input)
	}

	return nil, fmt.Errorf("%w: %s", ErrUnknownTool, name)
}
