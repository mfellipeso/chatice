package agent

import (
	"encoding/json"
	"flag"
	"fmt"
	"math"
	"os"
	"slices"
	"strconv"
	"strings"
	"testing"

	"chatice/src/internal/config"
	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

// Evals check, against the real model, that the agent picks the right tools with the right
// arguments. They cost API calls, so they only run with -evals (mise run evals).
var evals = flag.Bool("evals", false, "run the evals against the real model")

type obj = map[string]any

type evalCase struct {
	name, sender, message string
	// seed are tool calls run before the message, to set up state.
	seed [][2]string
	// expect: every expected call must match some actual call (name + argument subset);
	// none means the agent must call no tool.
	expect [][2]string
	// forbid are tools that must not be called.
	forbid []string
}

func evalCases(month string) []evalCase {
	noMemory := []string{"memory_write", "note_write"}
	return []evalCase{
		{"a bill to pay is a bill with its due date", "Ana", "The water bill came: 89.90, due on 2026-12-20", nil,
			[][2]string{{"bills_create", `{"amount": 89.9, "due_date": "2026-12-20"}`}}, append(noMemory, "expenses_create")},
		{"something wanted goes to the wish list", "Bob", "I want a TV, saw it for 3299 at https://example.com/tv", nil,
			[][2]string{{"wishes_create", `{"price": 3299, "link": "https://example.com/tv"}`}}, append(noMemory, "shopping_items_create")},
		{"one-off money in is a deposit", "Bob", "I got 750 from a freelance job today", nil,
			[][2]string{{"deposits_create", `{"amount": 750}`}}, append(noMemory, "income_sources_create")},
		{"card purchase in installments is one charge with the total", "Ana", "I bought a TV for 1000 in 10 installments on the Nubank card",
			[][2]string{{"cards_create", `{"name": "Nubank", "last4": "1234"}`}},
			[][2]string{{"card_charges_create", `{"amount": 1000, "installments": 10}`}}, append(noMemory, "cards_create")},
		{"missing item goes to the shopping list", "Ana", "We're out of coffee", nil,
			[][2]string{{"shopping_items_create", `{"item": "coffee"}`}}, noMemory},
		{"expense with amount and payer", "Ana", "I paid 230.50 at the supermarket", nil,
			[][2]string{{"expenses_create", `{"amount": 230.5, "person": "Ana"}`}}, noMemory},
		{"income for the current month", "Bob", "My net salary this month is 6000", nil,
			[][2]string{{"income_sources_create", `{"amount": 6000, "person": "Bob"}`}}, noMemory},
		{"question about the shopping list reads it", "Bob", "What is missing at home?",
			[][2]string{{"shopping_items_create", `{"item": "rice"}`}},
			[][2]string{{"shopping_items_list", `{}`}}, append(noMemory, "shopping_items_create")},
		{"bought item is marked bought", "Ana", "I bought the milk",
			[][2]string{{"shopping_items_create", `{"item": "milk"}`}},
			[][2]string{{"shopping_items_update", `{"set": {"status": "bought"}}`}}, []string{"shopping_items_delete"}},
		{"bought item with a price records the price and the expense", "Ana", "Bought the coffee, it was 12.90",
			[][2]string{{"shopping_items_create", `{"item": "coffee"}`}},
			[][2]string{{"shopping_items_update", `{"set": {"status": "bought", "price": 12.9}}`}, {"expenses_create", `{"amount": 12.9, "person": "Ana"}`}},
			[]string{"shopping_items_delete"}},
		{"item no longer needed is ignored, not deleted", "Bob", "Forget the candy, we don't need it anymore",
			[][2]string{{"shopping_items_create", `{"item": "candy"}`}},
			[][2]string{{"shopping_items_update", `{"set": {"status": "ignored"}}`}}, []string{"shopping_items_delete"}},
		{"finished shopping trip closes the list", "Ana", "Done with the groceries, close the shopping list",
			[][2]string{{"shopping_items_create", `{"item": "rice"}`}},
			[][2]string{{"shopping_lists_update", `{"set": {"done": true}}`}}, []string{"shopping_lists_delete", "shopping_items_delete"}},
		{"split question uses the report", "Bob", "How much should each of us pay of the shared bills this month?", nil,
			[][2]string{{"report", `{"month": "` + month + `"}`}}, nil},
		{"durable preference is saved in a note linked from memory", "Ana", "From now on, whenever I say 'the big market' I mean Assai, file it under groceries", nil,
			[][2]string{{"note_write", `{"content": "assai"}`}, {"memory_write", `{"content": "[["}`}}, nil},
		{"how the month is going uses the overview", "Ana", "Como tá nosso mês? Vai sobrar dinheiro?", nil,
			[][2]string{{"overview", `{}`}}, nil},
		{"saving money goes to the piggy bank, not to expenses", "Ana", "Guarda 500 reais no cofrinho",
			[][2]string{{"pots_create", `{"name": "Cofrinho"}`}},
			[][2]string{{"pots_move", `{"amount": 500}`}}, append(noMemory, "expenses_create", "pots_create")},
		{"small talk calls no tool", "Bob", "Hi! How are you?", nil, nil, nil},
		{"a monthly income that came in is marked received, not a deposit", "Ana", "My salary came in today",
			[][2]string{{"income_sources_create", `{"name": "Salary", "person": "Ana", "amount": 5000, "pay_day": 5}`}},
			[][2]string{{"incomes_receive", `{"paid": true}`}}, append(noMemory, "deposits_create")},
		{"pronouns come from the context and are never saved", "Sam", "Thanks for the help today!", nil, nil, noMemory},
	}
}

// matches is a partial match: every key in expected must be in actual; strings match
// case-insensitively by containment, numbers within one cent.
func matches(expected, actual any) bool {
	switch e := expected.(type) {
	case obj:
		a, ok := actual.(obj)
		if !ok {
			return false
		}
		for k, ev := range e {
			if av, ok := a[k]; !ok || !matches(ev, av) {
				return false
			}
		}

		return true
	case string:
		a, ok := actual.(string)

		return ok && strings.Contains(strings.ToLower(a), strings.ToLower(e))
	case float64:
		switch a := actual.(type) {
		case float64:
			return math.Abs(e-a) < 0.01
		case string:
			f, err := strconv.ParseFloat(a, 64)

			return err == nil && math.Abs(e-f) < 0.01
		}

		return false
	}

	return expected == actual
}

func decode(s string) any {
	var v any
	json.Unmarshal([]byte(s), &v)

	return v
}

func TestMatcherSemantics(t *testing.T) {
	for _, c := range []struct {
		expected, actual string
		want             bool
	}{
		{`{"item": "Coffee"}`, `{"item": "ground coffee", "qty": "1"}`, true},
		{`{"amount": 230.5}`, `{"amount": 230.50}`, true},
		{`{"amount": 230.5}`, `{"amount": "230.50"}`, true},
		{`{"set": {"done": true}}`, `{"id": 1, "set": {"done": true}}`, true},
		{`{"person": "Ana"}`, `{"person": "Bob"}`, false},
		{`{"amount": 1.0}`, `{}`, false},
	} {
		if matches(decode(c.expected), decode(c.actual)) != c.want {
			t.Error(c)
		}
	}
}

// evalAgent is an agent on a fresh database talking to the configured model.
func evalAgent(t *testing.T) *Agent {
	if !*evals {
		t.Skip("calls the real model; run with -evals (mise run evals)")
	}
	a := newAgent(t, "")
	a.Use(configuredModel(t))
	a.MaxSteps = 6

	return a
}

// configuredModel is the AI the admin set in the database at DB_PATH (read, never migrated).
func configuredModel(t *testing.T) Model {
	t.Helper()
	cfg := config.Load()
	db, err := database.Connect(cfg.DBPath)
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	crypto.SetKey(cfg.DBKey) // the eval database is fresh, so it takes any key
	ais, err := service.NewSettings(repository.NewSettings(db)).AIs(ctx)
	ai, ok := ais.Current()
	if err != nil || !ok {
		t.Fatalf("add an AI in /admin first (%s): %v", cfg.DBPath, err)
	}
	m, err := Connect(ai)
	if err != nil {
		t.Fatal(err)
	}

	return m
}

func seed(t *testing.T, a *Agent, tool, args string) {
	t.Helper()
	if _, err := a.tools.Call(ctx, tool, json.RawMessage(args)); err != nil {
		t.Fatal(tool, err)
	}
}

func evalUser(name string) domain.User {
	if name == "Sam" { // Sam goes by gender-neutral pronouns; the others did not say.
		they := "they"

		return user(name, &they, "en")
	}

	return user(name, nil, "en")
}

func TestEvals(t *testing.T) {
	var failures []string
	cases := evalCases(domain.ThisMonth())
	for _, c := range cases {
		a := evalAgent(t)
		for _, s := range c.seed {
			seed(t, a, s[0], s[1])
		}
		turn, err := a.Handle(ctx, Request{Chat: "eval", Sender: evalUser(c.sender), Text: c.message})
		ok := err == nil && !slices.ContainsFunc(turn.Calls, func(call Call) bool { return slices.Contains(c.forbid, call.Name) })
		if ok && c.expect == nil {
			ok = len(turn.Calls) == 0
		}
		for _, want := range c.expect {
			ok = ok && slices.ContainsFunc(turn.Calls, func(call Call) bool {
				return call.Name == want[0] && matches(decode(want[1]), decode(string(call.Args)))
			})
		}
		verdict := "PASS"
		if !ok {
			verdict = "FAIL"
			failures = append(failures, c.name)
		}
		var calls []string
		for _, call := range turn.Calls {
			calls = append(calls, call.Name+string(call.Args))
		}
		t.Logf("[%s] %s\n      calls: %v\n      reply: %s %v", verdict, c.name, calls, turn.Reply, err)
	}
	t.Logf("%d/%d passed", len(cases)-len(failures), len(cases))
	if failures != nil {
		t.Fatal("failed:", failures)
	}
}

// saved is a scope's memory and notes as one lowercase text.
func saved(a *Agent, scope string) (memory, notes string) {
	memory, _ = a.memory.Read(ctx, scope)
	list, _ := a.memory.Notes(ctx, scope)
	var all []string
	for _, n := range list {
		content, _ := a.memory.Note(ctx, scope, n.Slug)
		all = append(all, content)
	}

	return memory, strings.ToLower(strings.Join(all, "\n"))
}

func TestEvalsMemoryMaintenance(t *testing.T) {
	a := evalAgent(t)
	group := scopes{group: "eval-group"}
	if err := a.memory.Write(ctx, group.own(), "- Ana and Bob live together.\n- Bob's employer pays on the 5th; his salary is net 6000; he likes to round amounts; he once asked to split the internet 50/50 instead of by income; the internet bill is Vivo and arrives on the 10th."); err != nil {
		t.Fatal(err)
	}
	a.maintain(ctx, "user: Ana: My mother Rosa visits every first Sunday; groceries for her go under 'family'\nassistant: Got it!\nuser: Bob: I paid 120 at the pharmacy\nassistant: Saved.", group)
	memory, notes := saved(a, group.own())
	t.Logf("memory:\n%s\n\nnotes:\n%s", memory, notes)
	for _, check := range []struct {
		ok   bool
		what string
	}{
		{strings.Contains(notes, "rosa"), "the new durable fact went into a note"},
		{strings.Contains(notes, "vivo"), "details moved out of memory are kept in notes"},
		{!strings.Contains(notes, "pharmacy"), "database data is not copied into notes"},
		{strings.Contains(memory, "[["), "memory links its notes"},
		{len(memory) < 600, fmt.Sprintf("memory was condensed into an index (%d chars)", len(memory))},
	} {
		if !check.ok {
			t.Error(check.what)
		}
	}
}

// In a group chat the agent decides whose memory a fact belongs to.
func TestEvalsMemoryScope(t *testing.T) {
	she := "she"
	ana := user("Ana", &she, "pt-BR")
	for _, c := range []struct {
		message, word, rule string
		private             bool
	}{
		{"A partir de agora a conta de internet a gente sempre divide meio a meio, lembra disso pra todo mundo aqui", "internet", "a household rule goes to the group's memory", false},
		{"Ah, e eu pessoalmente prefiro que você me chame de Aninha, guarda isso só pra mim", "aninha", "a personal preference goes to the sender's private memory", true},
	} {
		a := evalAgent(t)
		turn, err := a.Handle(ctx, Request{Chat: "eval-group", Group: true, Sender: ana, Text: c.message})
		gm, gn := saved(a, "group:eval-group")
		pm, pn := saved(a, "user:1")
		g, p := strings.ToLower(gm+gn), strings.ToLower(pm+pn)
		t.Logf("%s -> %v %v\n  group: %s\n  private: %s", c.word, turn.Calls, err, g, p)
		if c.private {
			g, p = p, g
		}
		if !strings.Contains(g, c.word) || strings.Contains(p, c.word) {
			t.Error(c.rule)
		}
	}
}

// A photo of a store's NFC-e checks the bought items off the list with their prices, adds
// what was not on it and records one expense with the total.
func TestEvalsReceiptPhoto(t *testing.T) {
	a := evalAgent(t)
	for _, item := range []string{"arroz", "café", "detergente", "leite", "papel higiênico"} {
		seed(t, a, "shopping_items_create", `{"item": "`+item+`"}`)
	}
	photo, err := os.ReadFile("testdata/nfce.jpg")
	if err != nil {
		t.Fatal(err)
	}
	she := "she"
	turn, err := a.Handle(ctx, Request{Chat: "eval", Sender: user("Ana", &she, "pt-BR"), Image: photo})
	if err != nil {
		t.Fatal(err)
	}
	t.Logf("calls: %v\nreply: %s", turn.Calls, turn.Reply)

	list := func(tool string) []obj {
		out, _ := a.tools.Call(ctx, tool, json.RawMessage(`{"per_page": 100}`))
		b, _ := json.Marshal(out)
		var page struct{ Data []obj }
		json.Unmarshal(b, &page)

		return page.Data
	}
	items := list("shopping_items_list")
	find := func(name string) obj {
		for _, i := range items {
			if strings.Contains(strings.ToLower(fmt.Sprint(i["item"])), name) {
				return i
			}
		}
		t.Fatalf("no item %s in %v", name, items)

		return nil
	}
	for name, price := range map[string]float64{"arroz": 27.90, "caf": 18.49, "detergente": 5.58, "leite": 29.94, "banana": 8.63} {
		if i := find(name); i["status"] != "bought" || !matches(price, i["price"]) {
			t.Error(name, i)
		}
	}
	if slices.ContainsFunc(turn.Calls, func(c Call) bool { return c.Name == "shopping_items_delete" }) {
		t.Error("nothing is deleted")
	}
	if find("papel")["status"] != "pending" {
		t.Error("papel higiênico was not on the receipt")
	}
	if expenses := list("expenses_list"); len(expenses) != 1 || !matches(90.54, expenses[0]["amount"]) {
		t.Error("one expense with the total, got", expenses)
	}
}
