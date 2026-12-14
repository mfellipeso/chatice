package service_test

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"slices"
	"strings"
	"testing"
	"time"

	"chatice/src/internal/database"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

type obj = map[string]any

type kit struct {
	t     *testing.T
	tools *service.Tools
}

func newKit(t *testing.T) kit {
	t.Helper()
	db, err := database.Open(context.Background(), ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })

	return kit{t, service.NewTools(service.NewHousehold(repository.NewHousehold(db)))}
}

// try runs a tool and returns its JSON output as plain maps.
func (k kit) try(name string, args obj) (obj, error) {
	raw, _ := json.Marshal(args)
	out, err := k.tools.Call(context.Background(), name, raw)
	if err != nil {
		return nil, err
	}
	text, _ := json.Marshal(out)
	var v obj
	json.Unmarshal(text, &v)

	return v, nil
}

func (k kit) call(name string, args obj) obj {
	k.t.Helper()
	v, err := k.try(name, args)
	if err != nil {
		k.t.Fatalf("%s %v: %v", name, args, err)
	}

	return v
}

func (k kit) fails(name string, args obj) {
	k.t.Helper()
	if _, err := k.try(name, args); err == nil {
		k.t.Fatalf("%s %v should fail", name, args)
	}
}

func (k kit) expense(amount float64, description, person, date string) obj {
	return k.call("expenses_create", obj{"amount": amount, "description": description, "category": "food", "person": person, "date": date})
}

func (k kit) charge(card obj, description string, amount float64, n any, date string) obj {
	return k.call("card_charges_create", obj{"card_id": card["id"], "description": description, "amount": amount, "installments": n, "date": date})
}

func data(page obj) []obj {
	var out []obj
	for _, r := range page["data"].([]any) {
		out = append(out, r.(obj))
	}

	return out
}

func first(page obj) obj { return data(page)[0] }

func eq(t *testing.T, got, want any, why ...any) {
	t.Helper()
	if fmt.Sprint(got) != fmt.Sprint(want) {
		t.Fatalf("got %v, want %v %v", got, want, why)
	}
}

func monthsAgo(n int) string {
	now := time.Now()

	return time.Date(now.Year(), now.Month()-time.Month(n), min(now.Day(), 28), 0, 0, 0, 0, time.Local).Format(time.DateOnly)
}

func today() string     { return time.Now().Format(time.DateOnly) }
func thisMonth() string { return today()[:7] }

func TestListPaginatesAndReportsTotal(t *testing.T) {
	k := newKit(t)
	for i := range 3 {
		k.expense(10+float64(i), "item", "ana", "2026-12-01")
	}
	page := k.call("expenses_list", obj{"page": 2, "per_page": 2})
	eq(t, page["total"], 3)
	eq(t, page["page"], 2)
	eq(t, page["per_page"], 2)
	eq(t, len(data(page)), 1)
}

func TestListSearchesTextColumns(t *testing.T) {
	k := newKit(t)
	k.expense(10, "supermarket run", "ana", "2026-12-01")
	k.expense(20, "gas station", "ana", "2026-12-01")
	page := k.call("expenses_list", obj{"search": "market"})
	eq(t, page["total"], 1)
	eq(t, first(page)["description"], "supermarket run")
}

func TestListReturnsOnlyRequestedFields(t *testing.T) {
	k := newKit(t)
	k.expense(12.34, "x", "ana", "2026-12-01")
	row := first(k.call("expenses_list", obj{"fields": "id,amount"}))
	eq(t, len(row), 2)
	eq(t, row["amount"], 12.34)
}

func TestListRejectsUnknownFieldsAndSort(t *testing.T) {
	k := newKit(t)
	k.fails("expenses_list", obj{"fields": "id,password"})
	k.fails("expenses_list", obj{"sort": "amount; DROP TABLE expenses"})
}

func TestListSortsAndFiltersByMonth(t *testing.T) {
	k := newKit(t)
	k.expense(5, "a", "ana", "2026-11-30")
	k.expense(7, "b", "ana", "2026-12-01")
	k.expense(9, "c", "ana", "2026-12-02")
	page := k.call("expenses_list", obj{"month": "2026-12", "sort": "-amount"})
	eq(t, page["total"], 2)
	eq(t, first(page)["amount"], 9)
}

func TestCreateAppliesDefaults(t *testing.T) {
	k := newKit(t)
	row := k.call("expenses_create", obj{"amount": 1.5, "description": "bread", "category": "food", "person": "ana"})
	eq(t, row["shared"], true)
	eq(t, row["date"], today())
	if row["id"].(float64) <= 0 {
		t.Fatal(row)
	}
}

func TestCreateRequiresMandatoryFields(t *testing.T) {
	newKit(t).fails("expenses_create", obj{"amount": 1.0})
}

func TestUpdateChangesWhitelistedFieldsOnly(t *testing.T) {
	k := newKit(t)
	item := k.call("shopping_items_create", obj{"item": "coffee"})
	eq(t, item["status"], "pending")
	eq(t, k.call("shopping_items_update", obj{"id": item["id"], "set": obj{"status": "bought"}})["status"], "bought")
	k.fails("shopping_items_update", obj{"id": item["id"], "set": obj{"rowid": 9}})
}

func TestUpdateConvertsMoney(t *testing.T) {
	k := newKit(t)
	e := k.expense(1, "x", "ana", "2026-12-01")
	eq(t, k.call("expenses_update", obj{"id": e["id"], "set": obj{"amount": 2.5}})["amount"], 2.5)
}

func TestDeleteRemovesRowAndErrorsWhenMissing(t *testing.T) {
	k := newKit(t)
	item := k.call("shopping_items_create", obj{"item": "milk"})
	k.call("shopping_items_delete", obj{"id": item["id"]})
	eq(t, k.call("shopping_items_list", obj{})["total"], 0)
	k.fails("shopping_items_delete", obj{"id": item["id"]})
}

func TestReportSplitsSharedExpensesByIncome(t *testing.T) {
	k := newKit(t)
	k.call("income_sources_create", obj{"name": "Salary", "person": "ana", "amount": 6000})
	k.call("income_sources_create", obj{"name": "Salary", "person": "bob", "amount": 4000})
	k.expense(1000, "rent", "ana", "2026-12-05")
	k.call("expenses_create", obj{"amount": 50, "description": "gift", "category": "personal", "person": "bob", "date": "2026-12-06", "shared": false})
	r := k.call("report", obj{"month": "2026-12"})
	eq(t, r["total"], 1050)
	eq(t, r["shared_total"], 1000)
	split := map[string]obj{}
	for _, s := range r["split"].([]any) {
		split[s.(obj)["person"].(string)] = s.(obj)
	}
	eq(t, split["ana"]["share"], 0.6)
	eq(t, split["ana"]["should_pay"], 600)
	eq(t, split["ana"]["balance"], 400)
	eq(t, split["bob"]["should_pay"], 400)
	eq(t, split["bob"]["balance"], -400)
}

func TestReportCategoriesCoverBillsAndCardPurchasesToo(t *testing.T) {
	k := newKit(t)
	k.expense(100, "food", "ana", "2026-12-05")
	k.call("bills_create", obj{"description": "Power", "amount": 200, "category": "home", "due_date": "2026-12-20"})
	card := k.call("cards_create", obj{"name": "Visa", "closing_day": 1, "due_day": 10})
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "Shoes", "amount": 300, "category": "clothes", "date": "2026-12-03"})
	r := k.call("report", obj{"month": "2026-12"})
	var cats []string
	for _, c := range r["by_category"].([]any) {
		cats = append(cats, c.(obj)["category"].(string))
	}
	eq(t, cats, []string{"clothes", "home", "food"}, "every expense, biggest first")
	eq(t, r["total"], 600)
}

func TestEveryToolIsDispatchableAndUnknownIsRejected(t *testing.T) {
	k := newKit(t)
	for _, s := range k.tools.Specs() {
		if _, err := k.try(s.Name, obj{}); err != nil && strings.HasPrefix(err.Error(), "unknown tool") {
			t.Errorf("%s: %v", s.Name, err)
		}
		eq(t, s.Schema.Type, "object", s.Name)
	}
	if _, err := k.try("nope", obj{}); err == nil || !strings.HasPrefix(err.Error(), "unknown tool") {
		t.Fatal(err)
	}
}

func TestEveryCallIsLoggedWithOutcomeAndDuration(t *testing.T) {
	var buf bytes.Buffer
	defer slog.SetDefault(slog.Default())
	slog.SetDefault(slog.New(slog.NewJSONHandler(&buf, nil)))
	k := newKit(t)
	k.call("shopping_items_create", obj{"item": "coffee"})
	k.fails("expenses_list", obj{"fields": "secret"})

	var events []obj
	for line := range strings.Lines(buf.String()) {
		var e obj
		json.Unmarshal([]byte(line), &e)
		if e["msg"] == "tool call" {
			events = append(events, e)
		}
	}
	eq(t, len(events), 2)
	eq(t, events[0]["tool"], "shopping_items_create")
	eq(t, events[0]["outcome"], "ok")
	if !strings.Contains(events[0]["args"].(string), "coffee") || events[0]["ms"] == nil {
		t.Fatal(events[0])
	}
	eq(t, events[1]["outcome"], "error")
	eq(t, events[1]["level"], "WARN")
	if !strings.Contains(events[1]["error"].(string), "secret") {
		t.Fatal(events[1])
	}
}

func TestGuideMentionsEveryTool(t *testing.T) {
	for _, s := range newKit(t).tools.Specs() {
		if !strings.Contains(service.Guide, s.Name) {
			t.Errorf("Guide does not mention %s", s.Name)
		}
	}
}

func TestItemsGoToTheLatestOpenListOrStartANewOne(t *testing.T) {
	k := newKit(t)
	firstItem := k.call("shopping_items_create", obj{"item": "coffee"})
	lists := k.call("shopping_lists_list", obj{})
	eq(t, lists["total"], 1, "a list is started when none is open")
	eq(t, firstItem["list_id"], first(lists)["id"])

	newer := k.call("shopping_lists_create", obj{"name": "Assai", "date": "2099-01-01"})
	eq(t, newer["done"], false)
	eq(t, k.call("shopping_items_create", obj{"item": "rice"})["list_id"], newer["id"], "the newest open list wins")

	k.call("shopping_lists_update", obj{"id": newer["id"], "set": obj{"done": true}})
	eq(t, k.call("shopping_items_create", obj{"item": "beans"})["list_id"], firstItem["list_id"], "done lists take no new items")

	explicit := k.call("shopping_items_create", obj{"item": "soap", "list_id": newer["id"], "qty": "2", "price": 3.5})
	eq(t, explicit["list_id"], newer["id"])
	eq(t, explicit["price"], 3.5)
	k.fails("shopping_items_create", obj{"item": "x", "list_id": 999})
}

func TestListsSummariseTheirItems(t *testing.T) {
	k := newKit(t)
	id := k.call("shopping_lists_create", obj{"date": "2026-12-05"})["id"]
	for _, it := range []struct {
		item, status string
		price        any
	}{{"coffee", "bought", 12.9}, {"milk", "bought", 5.1}, {"rice", "pending", nil}, {"candy", "ignored", nil}} {
		i := k.call("shopping_items_create", obj{"item": it.item, "list_id": id, "price": it.price})
		k.call("shopping_items_update", obj{"id": i["id"], "set": obj{"status": it.status}})
	}
	got := k.call("shopping_lists_list", obj{"id": id})
	eq(t, got["total"], 1)
	l := first(got)
	eq(t, l["items"], 3, "ignored items do not count")
	eq(t, l["bought"], 2)
	eq(t, l["total"], 18)
	eq(t, l["date"], "2026-12-05")

	pending := first(k.call("shopping_items_list", obj{"list_id": id, "status": "pending"}))
	eq(t, pending["item"], "rice")
	k.fails("shopping_items_update", obj{"id": pending["id"], "set": obj{"status": "lost"}})

	k.call("shopping_lists_delete", obj{"id": id})
	eq(t, k.call("shopping_items_list", obj{})["total"], 0, "deleting a list deletes its items")
}

func TestListsSortNewestFirst(t *testing.T) {
	k := newKit(t)
	k.call("shopping_lists_create", obj{"date": "2026-11-01"})
	k.call("shopping_lists_create", obj{"date": "2026-12-01"})
	eq(t, first(k.call("shopping_lists_list", obj{}))["date"], "2026-12-01")
}

func TestCardStateFollowsInstallments(t *testing.T) {
	k := newKit(t)
	// Closing on day 1 puts every purchase on the next month's bill, so the test does not
	// depend on today. "This bill" is the one due this month, as on the home page.
	card := k.call("cards_create", obj{"name": "Nubank", "last4": "1234", "closing_day": 1, "due_day": 8, "credit_limit": 5000})
	tv := k.charge(card, "TV", 1000, 10, monthsAgo(2))
	eq(t, tv["installment"], 2, "first bill last month: second installment now")
	eq(t, tv["installment_amount"], 100)
	k.charge(card, "Old", 300, 3, monthsAgo(12))
	k.charge(card, "Lunch", 50, nil, monthsAgo(0))

	c := first(k.call("cards_list", obj{"id": card["id"]}))
	eq(t, c["bill"], 100, "this bill: a TV installment; lunch is on the next one")
	eq(t, c["used"], 950, "nine TV installments left plus lunch")
	eq(t, c["available"], 4050)
}

func TestInstallmentRemainderGoesToTheFirstBill(t *testing.T) {
	k := newKit(t)
	card := k.call("cards_create", obj{"name": "Inter", "closing_day": 2})
	k.charge(card, "Shoes", 100, 3, thisMonth()+"-01")
	c := first(k.call("cards_list", obj{"id": card["id"]}))
	eq(t, c["bill"], 33.34)
	eq(t, c["used"], 100)
}

func TestCardsRejectBadLast4AndInstallments(t *testing.T) {
	k := newKit(t)
	k.fails("cards_create", obj{"name": "X", "last4": "12a4"})
	k.fails("cards_create", obj{"name": "X", "closing_day": 32})
	card := k.call("cards_create", obj{"name": "X"})
	k.fails("card_charges_create", obj{"card_id": card["id"], "description": "x", "amount": 1, "installments": 0})
}

func TestBalanceCountsReceivedIncomeAndDepositsMinusSpending(t *testing.T) {
	k := newKit(t)
	salary := k.call("income_sources_create", obj{"name": "Salary", "person": "Ana", "amount": 1000, "pay_day": 1})
	k.call("incomes_receive", obj{"id": salary["id"], "month": thisMonth(), "paid": true})
	k.call("income_sources_create", obj{"name": "Rent", "amount": 500, "pay_day": 31})
	k.call("deposits_create", obj{"description": "freelance", "amount": 200})
	k.call("deposits_create", obj{"description": "old", "amount": 999, "date": monthsAgo(1)})
	k.expense(300, "market", "Ana", monthsAgo(0))
	for _, b := range []struct {
		amount float64
		paid   bool
	}{{50, true}, {70, false}} {
		bill := k.call("bills_create", obj{"description": "bill", "amount": b.amount, "due_date": monthsAgo(0)})
		k.call("bills_update", obj{"id": bill["id"], "set": obj{"paid": b.paid}})
	}
	b := k.call("balance", obj{})
	eq(t, b["income_received"], 1000, "only the income marked received")
	eq(t, b["to_receive"], 500)
	eq(t, b["deposits"], 200, "only this month's money in")
	eq(t, b["spent"], 350, "paid bills are spent too, open ones not yet")
	eq(t, b["balance"], 1000+200-350)
}

func TestIncomeSourcesRejectBadPayDay(t *testing.T) {
	newKit(t).fails("income_sources_create", obj{"name": "x", "pay_day": 0})
}

func TestFixedBillPaymentsArePerMonth(t *testing.T) {
	k := newKit(t)
	net := k.call("fixed_bills_create", obj{"name": "Internet", "amount": 120, "due_day": 10, "method": "pix"})
	paid := func(month string) any { return first(k.call("fixed_bills_list", obj{"month": month}))["paid"] }
	eq(t, paid("2001-01"), false)
	k.call("fixed_bills_pay", obj{"id": net["id"], "month": "2001-01", "paid": true})
	eq(t, paid("2001-01"), true)
	eq(t, paid("2001-02"), false, "each month is paid on its own")
	eq(t, first(k.call("fixed_bills_list", obj{}))["paid"], false, "defaults to the current month")
	k.call("fixed_bills_pay", obj{"id": net["id"], "month": "2001-01", "paid": false})
	eq(t, paid("2001-01"), false)
	k.fails("fixed_bills_pay", obj{"id": net["id"], "month": "Jan", "paid": true})
}

func TestAPaidFixedBillKeepsWhatWasPaidAndWhen(t *testing.T) {
	k := newKit(t)
	net := k.call("fixed_bills_create", obj{"name": "Internet", "amount": 120, "due_day": 25})
	for _, m := range []string{"2001-01", thisMonth()} {
		k.call("fixed_bills_pay", obj{"id": net["id"], "month": m, "paid": true})
	}
	k.call("fixed_bills_update", obj{"id": net["id"], "set": obj{"amount": 150}})
	row := first(k.call("fixed_bills_list", obj{}))
	eq(t, row["amount"], 150)
	eq(t, row["paid_amount"], 120, "the payment keeps its own amount")
	var dates []string
	for _, r := range data(k.call("transactions_list", obj{"sort": "date"})) {
		dates = append(dates, r["date"].(string))
	}
	eq(t, dates, []string{"2001-01-25", today()}, "a past month on its due day, this month on the day it was paid")
}

func TestPayingTheCurrentCardBillFreesItsLimit(t *testing.T) {
	k := newKit(t)
	card := k.call("cards_create", obj{"name": "Visa", "closing_day": 2, "due_day": 10, "credit_limit": 1000})
	// Bought on the 1st, before closing on the 2nd: this month's bill, the one home shows to pay.
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "TV", "amount": 300, "installments": 3, "date": thisMonth() + "-01"})
	row := func() obj { return first(k.call("cards_list", obj{})) }
	eq(t, row()["bill"], 100, "this month's bill")
	eq(t, row()["used"], 300)
	home := k.call("overview", obj{})
	eq(t, home["cards"].([]any)[0].(obj)["bill"], 100, "home agrees with the card page")
	k.call("cards_pay", obj{"id": card["id"], "month": thisMonth(), "paid": true})
	eq(t, row()["used"], 200, "the paid bill no longer holds the limit")
	eq(t, row()["available"], 800)
}

func TestEmptyCreatesUseTheDefaults(t *testing.T) {
	newKit(t).call("shopping_lists_create", obj{})
}

func TestAPotCannotGoBelowZero(t *testing.T) {
	k := newKit(t)
	pot := k.call("pots_create", obj{"name": "trip"})
	k.call("pots_move", obj{"pot_id": pot["id"], "amount": 50})
	k.fails("pots_move", obj{"pot_id": pot["id"], "amount": -80})
	k.call("pots_move", obj{"pot_id": pot["id"], "amount": -50})
}

func TestDeletingAFixedBillKeepsWhatWasAlreadyPaid(t *testing.T) {
	k := newKit(t)
	net := k.call("fixed_bills_create", obj{"name": "Internet", "amount": 120, "due_day": 10})
	k.call("fixed_bills_pay", obj{"id": net["id"], "month": "2001-01", "paid": true})
	k.call("fixed_bills_delete", obj{"id": net["id"]})
	left := k.call("transactions_list", obj{})
	eq(t, left["total"], 1, "the payment stays in the history")
	eq(t, first(left)["amount"], 120)
}

func TestTransactionsCreateTakesAType(t *testing.T) {
	k := newKit(t)
	tx := k.call("transactions_create", obj{"description": "gift", "amount": 50, "type": "income"})
	eq(t, tx["type"], "income")
	eq(t, tx["kind"], "income")
	eq(t, k.call("transactions_create", obj{"description": "pharmacy", "amount": 5, "type": "one_off"})["type"], "one_off")
	k.fails("transactions_create", obj{"amount": 1, "type": "saving"})
}

func TestLedgerEntriesNeedADescriptionAndAnAmount(t *testing.T) {
	k := newKit(t)
	k.fails("transactions_create", obj{"description": "x"})
	k.fails("transactions_create", obj{"amount": 5})
	k.fails("transactions_create", obj{"description": "  ", "amount": 5})
	k.fails("transactions_create", obj{"description": "x", "amount": 0})
	eq(t, k.call("transactions_list", obj{})["total"], 0)
}

func TestSameDayEntriesListNewestFirst(t *testing.T) {
	k := newKit(t)
	k.expense(10, "food", "ana", "2026-12-01")
	k.expense(20, "food", "ana", "2026-12-01")
	k.call("deposits_create", obj{"description": "a", "amount": 1, "date": "2026-12-01"})
	k.call("deposits_create", obj{"description": "b", "amount": 2, "date": "2026-12-01"})
	k.call("shopping_lists_create", obj{"name": "a", "date": "2026-12-01"})
	k.call("shopping_lists_create", obj{"name": "b", "date": "2026-12-01"})
	eq(t, first(k.call("expenses_list", obj{}))["amount"], 20)
	eq(t, first(k.call("deposits_list", obj{}))["description"], "b")
	eq(t, first(k.call("transactions_list", obj{}))["description"], "b")
	eq(t, first(k.call("transactions_list", obj{"sort": "done,-date,-id"}))["description"], "b")
	eq(t, first(k.call("shopping_lists_list", obj{}))["name"], "b")
	card := k.call("cards_create", obj{"name": "Visa"})
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "a", "amount": 1, "date": "2026-12-01"})
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "b", "amount": 1, "date": "2026-12-01"})
	eq(t, first(k.call("card_charges_list", obj{}))["description"], "b")
}

func TestCategoriesListTheUsedOnesMostUsedFirst(t *testing.T) {
	k := newKit(t)
	eq(t, k.call("categories_list", obj{})["data"], []any{})
	k.expense(10, "food", "ana", "2026-12-01")
	k.expense(10, "food", "ana", "2026-12-02")
	k.call("transactions_create", obj{"description": "bus", "amount": 5, "category": "transport"})
	k.call("transactions_create", obj{"description": "x", "amount": 5, "category": " "})
	card := k.call("cards_create", obj{"name": "Visa"})
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "Shoes", "amount": 300, "category": "clothes"})
	eq(t, k.call("categories_list", obj{"per_page": 100})["data"], []any{"food", "clothes", "transport"})
}

func TestLedgerFiltersByCategoryAndPersonInTheQuery(t *testing.T) {
	k := newKit(t)
	add := func(amount float64, category, person string) {
		k.call("expenses_create", obj{"amount": amount, "description": "x", "category": category, "person": person})
	}
	add(10, "food", "ana")
	add(20, "food", "bob")
	add(30, "fun", "ana")
	page := k.call("transactions_list", obj{"category": "food", "person": "ana", "per_page": 1})
	eq(t, page["total"], 1)
	eq(t, first(page)["amount"], 10)
}

func TestTextFiltersTakeSeveralValues(t *testing.T) {
	k := newKit(t)
	add := func(amount float64, category, person string) {
		k.call("expenses_create", obj{"amount": amount, "description": "x", "category": category, "person": person})
	}
	add(10, "food", "ana")
	add(20, "fun", "bob")
	add(30, "home", "ana")
	k.call("transactions_create", obj{"description": "salary", "amount": 100, "type": "income"})
	eq(t, k.call("transactions_list", obj{"category": "food, fun"})["total"], 2)
	eq(t, k.call("transactions_list", obj{"person": "ana,bob", "category": "home,fun"})["total"], 2)
	eq(t, k.call("transactions_list", obj{"type": "income,one_off"})["total"], 4)
	eq(t, k.call("expenses_list", obj{"category": "food,home"})["total"], 2)
	list := k.call("shopping_lists_create", obj{})
	item := k.call("shopping_items_create", obj{"item": "rice", "list_id": list["id"]})
	k.call("shopping_items_create", obj{"item": "beans", "list_id": list["id"]})
	k.call("shopping_items_update", obj{"id": item["id"], "set": obj{"status": "bought"}})
	eq(t, k.call("shopping_items_list", obj{"status": "pending,bought"})["total"], 2)
	eq(t, k.call("shopping_items_list", obj{"status": "bought"})["total"], 1)
}

func TestCardChargesAndBillsFilterByCategory(t *testing.T) {
	k := newKit(t)
	card := k.call("cards_create", obj{"name": "Visa"})
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "Shoes", "amount": 300, "category": "clothes"})
	k.call("card_charges_create", obj{"card_id": card["id"], "description": "Gas", "amount": 50, "category": "car"})
	k.call("bills_create", obj{"description": "Power", "amount": 200, "category": "home", "due_date": "2026-12-20"})
	eq(t, k.call("card_charges_list", obj{"category": "clothes"})["total"], 1)
	eq(t, k.call("bills_list", obj{"category": "home,car"})["total"], 1)
	eq(t, k.call("deposits_list", obj{"person": "ana,bob"})["total"], 0)
}

func TestCategoriesAreTrimmedAndRefuseCommas(t *testing.T) {
	k := newKit(t)
	row := k.call("expenses_create", obj{"amount": 1, "description": "x", "category": "  food ", "person": "ana"})
	eq(t, row["category"], "food")
	k.fails("expenses_create", obj{"amount": 1, "description": "x", "category": "bars, food", "person": "ana"})
	k.fails("transactions_create", obj{"amount": 1, "description": "x", "category": "a,b"})
	k.fails("expenses_update", obj{"id": row["id"], "set": obj{"category": "a,b"}})
	k.fails("transactions_update", obj{"id": row["id"], "set": obj{"category": "a,b"}})
	eq(t, k.call("transactions_update", obj{"id": row["id"], "set": obj{"category": " home "}})["category"], "home")
	eq(t, k.call("transactions_list", obj{"category": "home"})["total"], 1)
}

func TestAFilterOfOnlyCommasMatchesNothing(t *testing.T) {
	k := newKit(t)
	k.expense(10, "x", "ana", "2026-12-01")
	eq(t, k.call("transactions_list", obj{"category": ", ,"})["total"], 0)
}

func TestABillCanWaitForItsAmount(t *testing.T) {
	k := newKit(t)
	bill := k.call("transactions_create", obj{"description": "water", "due_date": "2026-12-20"})
	eq(t, bill["type"], "bill")
	k.fails("transactions_create", obj{"description": "water", "due_date": "2026-12-20", "amount": 0})
	k.fails("transactions_create", obj{"description": "water"})
}

func TestLedgerSortsPaidBillsLast(t *testing.T) {
	k := newKit(t)
	bill := k.call("bills_create", obj{"description": "water", "due_date": "2026-12-20"})
	k.call("bills_update", obj{"id": bill["id"], "set": obj{"paid": true}})
	k.expense(10, "food", "ana", "2026-12-01")
	pot := k.call("pots_create", obj{"name": "trip"})
	k.call("pots_move", obj{"pot_id": pot["id"], "amount": 5, "date": "2026-12-02"})
	rows := data(k.call("transactions_list", obj{"sort": "done,-date"}))
	eq(t, rows[len(rows)-1]["description"], "water")
}

func TestEveryDatedListFiltersByMonth(t *testing.T) {
	k := newKit(t)
	for _, date := range []string{"2026-11-03", "2026-12-01"} {
		k.call("shopping_lists_create", obj{"date": date})
		k.call("deposits_create", obj{"description": "x", "amount": 1, "date": date})
		k.call("bills_create", obj{"description": "x", "due_date": date})
	}
	card := k.call("cards_create", obj{"name": "Nu"})
	k.charge(card, "x", 1, nil, "2026-11-03")
	for _, tool := range []string{"shopping_lists_list", "deposits_list", "bills_list", "card_charges_list"} {
		eq(t, k.call(tool, obj{"month": "2026-11"})["total"], 1, tool)
	}
	k.call("wishes_create", obj{"item": "TV"})
	eq(t, k.call("wishes_list", obj{"month": thisMonth()})["total"], 1)
}

func TestIncomesCountAsReceivedOnlyOnceMarked(t *testing.T) {
	k := newKit(t)
	rent := k.call("income_sources_create", obj{"name": "Rent", "amount": 500, "pay_day": 1})
	balance := func(m string) obj { return k.call("balance", obj{"month": m}) }
	paid := func(m string) any { return first(k.call("income_sources_list", obj{"month": m}))["paid"] }
	eq(t, balance("2001-01")["income_received"], 0, "a past month too")
	eq(t, balance("2001-01")["to_receive"], 500)
	k.call("incomes_receive", obj{"id": rent["id"], "month": "2001-01", "paid": true})
	eq(t, balance("2001-01")["income_received"], 500)
	eq(t, balance("2001-01")["to_receive"], 0)
	eq(t, balance("2001-01")["deposits"], 0, "a received income is not a deposit")
	eq(t, paid("2001-01"), true)
	eq(t, paid("2001-02"), false, "marked month by month")
	eq(t, k.call("deposits_list", obj{})["total"], 0)
	k.call("incomes_receive", obj{"id": rent["id"], "month": "2001-01", "paid": false})
	eq(t, balance("2001-01")["income_received"], 0)
}

func TestPurchasesAndDepositsNeedAnAmount(t *testing.T) {
	k := newKit(t)
	card := k.call("cards_create", obj{"name": "Visa"})
	k.fails("card_charges_create", obj{"card_id": card["id"], "description": "x", "amount": 0})
	k.fails("card_charges_create", obj{"card_id": card["id"], "description": "x"})
	k.fails("deposits_create", obj{"description": "x", "amount": 0})
	eq(t, k.call("card_charges_list", obj{})["total"], 0)
}

func TestABillMadeOneOffAndBackKeepsItsDueDate(t *testing.T) {
	k := newKit(t)
	bill := k.call("bills_create", obj{"description": "Water", "amount": 80, "due_date": "2026-12-25"})
	set := func(ty string) obj {
		return k.call("transactions_update", obj{"id": bill["id"], "set": obj{"type": ty}})
	}
	eq(t, set("one_off")["due_date"], nil)
	eq(t, set("bill")["due_date"], "2026-12-25")
}

func TestAFuturePurchaseNamesItsFirstBill(t *testing.T) {
	k := newKit(t)
	card := k.call("cards_create", obj{"name": "Visa", "closing_day": 2})
	for _, date := range []string{"2099-03-01", "2099-03-05"} {
		k.charge(card, date, 100, 2, date)
	}
	rows := data(k.call("card_charges_list", obj{"sort": "date"}))
	eq(t, rows[0]["first_bill"], "2099-03", "before closing: that month's bill")
	eq(t, rows[1]["first_bill"], "2099-04", "after closing: the next one")
}

func TestBillsListUnpaidFirstByDueDate(t *testing.T) {
	k := newKit(t)
	for _, b := range []struct {
		d, due string
		paid   bool
	}{{"water", "2026-12-20", false}, {"power", "2026-12-10", true}, {"gas", "2026-12-15", false}} {
		bill := k.call("bills_create", obj{"description": b.d, "amount": 50, "due_date": b.due})
		k.call("bills_update", obj{"id": bill["id"], "set": obj{"paid": b.paid}})
	}
	var order []string
	for _, r := range data(k.call("bills_list", obj{})) {
		order = append(order, r["description"].(string))
	}
	eq(t, order, []string{"gas", "water", "power"})
	eq(t, k.call("bills_list", obj{"paid": false})["total"], 2)
}

func TestWishesKeepItemLinkAndPrice(t *testing.T) {
	k := newKit(t)
	w := k.call("wishes_create", obj{"item": "TV", "link": "https://example.com/tv", "price": 3299.9})
	eq(t, w["price"], 3299.9)
	eq(t, w["bought"], false)
}

func TestOverviewSumsTheMonthAndListsTheAgenda(t *testing.T) {
	k := newKit(t)
	m := "2020-03"
	salary := k.call("income_sources_create", obj{"name": "Salary", "amount": 1000, "pay_day": 5})
	k.call("incomes_receive", obj{"id": salary["id"], "month": m, "paid": true})
	k.call("deposits_create", obj{"description": "freelance", "amount": 200, "date": "2020-03-10"})
	k.call("deposits_create", obj{"description": "other month", "amount": 999, "date": "2020-04-10"})
	k.expense(300, "market", "Ana", "2020-03-02")
	k.call("bills_create", obj{"description": "Water", "amount": 100, "due_date": "2020-03-12"})
	light := k.call("bills_create", obj{"description": "Light", "amount": 50, "due_date": "2020-03-20"})
	k.call("bills_update", obj{"id": light["id"], "set": obj{"paid": true}})
	net := k.call("fixed_bills_create", obj{"name": "Internet", "amount": 120, "due_day": 10})
	k.call("fixed_bills_pay", obj{"id": net["id"], "month": m, "paid": true})
	card := k.call("cards_create", obj{"name": "Nubank", "closing_day": 28, "due_day": 5, "credit_limit": 1000})
	k.charge(card, "tv", 600, 3, "2020-02-10")

	o := k.call("overview", obj{"month": m})
	out := o["out"].(obj)
	eq(t, o["month"], m)
	eq(t, o["income"].(obj)["money_in"], 1200, "incomes plus this month's deposits")
	eq(t, out["cards"], 200, "second installment of the tv")
	eq(t, out["bills"], 150)
	eq(t, out["fixed"], 120)
	eq(t, out["spend"], 300)
	eq(t, out["total"], 770)
	eq(t, o["paid_out"], 300+50+120, "spending plus paid bills")
	eq(t, o["spare"], 430)

	status := map[string]any{}
	var days []float64
	for _, a := range o["agenda"].([]any) {
		status[a.(obj)["name"].(string)] = a.(obj)["status"]
		days = append(days, a.(obj)["day"].(float64))
	}
	eq(t, status["Water"], "late", "unpaid after its due date")
	eq(t, status["Light"], "paid")
	eq(t, status["Internet"], "paid")
	eq(t, status["Salary"], "received")
	if !slices.IsSorted(days) {
		t.Fatalf("agenda in day order: %v", days)
	}

	history := o["history"].([]any)
	eq(t, len(history), 6)
	eq(t, history[0].(obj)["month"], "2019-10")
	eq(t, history[5].(obj)["month"], m)
	eq(t, history[5].(obj)["money_out"], 770)
	eq(t, o["cards"].([]any)[0].(obj)["bill"], 200)
	k.fails("overview", obj{"month": "2020-13"})
}

func TestEveryEntryLivesInOneLedgerWithItsType(t *testing.T) {
	k := newKit(t)
	k.expense(30, "lunch", "ana", "2026-12-01")
	bill := k.call("bills_create", obj{"description": "Water", "amount": 90, "due_date": "2026-12-20"})
	k.call("deposits_create", obj{"description": "freelance", "amount": 500, "date": "2026-12-03"})
	card := k.call("cards_create", obj{"name": "Nubank"})
	k.charge(card, "tv", 900, 3, "2026-12-04")
	net := k.call("fixed_bills_create", obj{"name": "Internet", "amount": 120, "due_day": 10})
	k.call("fixed_bills_pay", obj{"id": net["id"], "month": "2026-12", "paid": true})

	all := k.call("transactions_list", obj{"month": "2026-12", "per_page": 100})
	eq(t, all["total"], 5)
	types := map[string]any{}
	for _, r := range data(all) {
		types[r["description"].(string)] = r["type"]
	}
	eq(t, types["lunch"], "one_off")
	eq(t, types["Water"], "bill")
	eq(t, types["freelance"], "income")
	eq(t, types["tv"], "installments")
	eq(t, types["Internet"], "fixed")

	eq(t, k.call("transactions_list", obj{"type": "bill"})["total"], 1)
	eq(t, k.call("expenses_list", obj{})["total"], 1, "a bill is not a plain expense")
	eq(t, k.call("bills_update", obj{"id": bill["id"], "set": obj{"paid": true}})["paid"], true)
	eq(t, k.call("bills_list", obj{"paid": true})["total"], 1)
	k.call("fixed_bills_pay", obj{"id": net["id"], "month": "2026-12", "paid": false})
	eq(t, k.call("transactions_list", obj{"type": "fixed"})["total"], 0)
}

func TestThePiggyBankKeepsSavingsOutOfTheMonth(t *testing.T) {
	k := newKit(t)
	k.call("income_sources_create", obj{"name": "Salary", "amount": 1000, "pay_day": 1})
	pot := k.call("pots_create", obj{"name": "Cofrinho", "target": 5000})
	k.call("pots_move", obj{"pot_id": pot["id"], "amount": 300})
	k.call("pots_move", obj{"pot_id": pot["id"], "amount": -100, "description": "pizza"})
	pots := first(k.call("pots_list", obj{}))
	eq(t, pots["balance"], 200)
	eq(t, pots["target"], 5000)
	o := k.call("overview", obj{"month": thisMonth()})
	eq(t, o["out"].(obj)["savings"], 200, "net saved this month")
	eq(t, o["spare"], 800, "saving is not spending but leaves the month")
	eq(t, o["out"].(obj)["spend"], 0)
	eq(t, o["pots"].([]any)[0].(obj)["balance"], 200)
	k.fails("pots_move", obj{"pot_id": pot["id"], "amount": 0})
}

func TestCardBillsArePaidPerMonth(t *testing.T) {
	k := newKit(t)
	card := k.call("cards_create", obj{"name": "Nubank", "closing_day": 28, "due_day": 5})
	k.charge(card, "tv", 300, 3, "2020-02-10")
	k.call("cards_pay", obj{"id": card["id"], "month": "2020-03", "paid": true})
	status := func(m string) any {
		for _, a := range k.call("overview", obj{"month": m})["agenda"].([]any) {
			if a.(obj)["kind"] == "card" {
				return a.(obj)["status"]
			}
		}

		return nil
	}
	eq(t, status("2020-04"), "late", "april bill never paid")
	eq(t, status("2020-03"), "paid")
}

func TestALedgerEntryCanChangeItsType(t *testing.T) {
	k := newKit(t)
	tx := k.call("transactions_create", obj{"description": "Gas", "amount": 80, "date": "2026-12-03"})
	eq(t, tx["type"], "one_off")
	set := func(ty string) (obj, error) {
		return k.try("transactions_update", obj{"id": tx["id"], "set": obj{"type": ty}})
	}
	b, _ := set("bill")
	eq(t, b["type"], "bill")
	eq(t, b["due_date"], "2026-12-03", "a bill needs a due date")
	i, _ := set("income")
	eq(t, i["type"], "income")
	eq(t, i["due_date"], nil)
	o, _ := set("one_off")
	eq(t, o["type"], "one_off")
	if _, err := set("card"); err == nil {
		t.Fatal("card entries come from a card")
	}
	card := k.call("cards_create", obj{"name": "Nubank"})
	ch := k.charge(card, "tv", 300, 3, "2026-12-04")
	k.fails("transactions_update", obj{"id": ch["id"], "set": obj{"type": "bill"}})
}
