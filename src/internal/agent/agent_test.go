package agent

import (
	"bytes"
	"context"
	"encoding/json"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func TestMain(m *testing.M) {
	crypto.SetKey("test key")
	slog.SetDefault(slog.New(slog.DiscardHandler))
	os.Exit(m.Run())
}

var ctx = context.Background()

// fake is an Ollama server: script maps each request to the assistant's message.
type fake struct {
	mu       sync.Mutex
	requests []chatRequest
}

func (f *fake) reqs() []chatRequest {
	f.mu.Lock()
	defer f.mu.Unlock()

	return slices.Clone(f.requests)
}

func serve(t *testing.T, script func(chatRequest) Message) (string, *fake) {
	f := &fake{}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req chatRequest
		if r.URL.Path != "/api/chat" || json.NewDecoder(r.Body).Decode(&req) != nil {
			http.Error(w, "bad request", http.StatusBadRequest)

			return
		}
		reply := script(req)
		f.mu.Lock()
		f.requests = append(f.requests, req)
		f.mu.Unlock()
		json.NewEncoder(w).Encode(map[string]any{"message": reply, "done": true})
	}))
	t.Cleanup(srv.Close)

	return srv.URL, f
}

// newAgent is an agent on a fresh database talking to url, with 4 tool rounds.
func newAgent(t *testing.T, url string) *Agent {
	t.Helper()
	db, err := database.Open(ctx, ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	tools := service.NewTools(service.NewHousehold(repository.NewHousehold(db)))
	a := New(tools, service.NewMemory(repository.NewMemory(db)), Ollama{BaseURL: url, APIKey: "k", Model: "m"})
	a.MaxSteps = 4

	return a
}

// user is a household member: Ana is user 1, anyone else user 2.
func user(name string, pronouns *string, locale string) domain.User {
	id := int64(2)
	if name == "Ana" {
		id = 1
	}

	return domain.User{ID: id, Username: strings.ToLower(name), DisplayName: name, Locale: locale, Pronouns: pronouns}
}

var ana = user("Ana", nil, "pt-BR")

func handle(t *testing.T, a *Agent, chat string, group bool, u domain.User, text string) Turn {
	t.Helper()
	turn, err := a.Handle(ctx, Request{Chat: chat, Group: group, Sender: u, Text: text})
	if err != nil {
		t.Fatal(err)
	}

	return turn
}

func toolCall(name string, args string) Message {
	var c ToolCall
	c.Function.Name, c.Function.Arguments = name, json.RawMessage(args)

	return Message{Role: "assistant", ToolCalls: []ToolCall{c}}
}

func text(s string) Message { return Message{Role: "assistant", Content: s} }

func toolsDone(req chatRequest) int {
	n := 0
	for _, m := range req.Messages {
		if m.Role == "tool" {
			n++
		}
	}

	return n
}

// callThen calls a tool on a turn's first request and answers once a tool result is in.
func callThen(name, args, reply string) func(chatRequest) Message {
	return func(req chatRequest) Message {
		if req.Messages[len(req.Messages)-1].Role == "tool" {
			return text(reply)
		}

		return toolCall(name, args)
	}
}

func last(req chatRequest) Message { return req.Messages[len(req.Messages)-1] }

func roles(req chatRequest) []string {
	var r []string
	for _, m := range req.Messages {
		r = append(r, m.Role)
	}

	return r
}

func toolNames(tools []Tool) []string {
	var names []string
	for _, t := range tools {
		names = append(names, t.Function.Name)
	}

	return names
}

func listItems(t *testing.T, a *Agent) string {
	t.Helper()
	out, err := a.tools.Call(ctx, "shopping_items_list", nil)
	if err != nil {
		t.Fatal(err)
	}
	b, _ := json.Marshal(out)

	return string(b)
}

func mem(a *Agent, scope string) string {
	s, _ := a.memory.Read(ctx, scope)

	return s
}

func TestRunsToolCallsAndReturnsTheFinalReply(t *testing.T) {
	url, f := serve(t, callThen("shopping_items_create", `{"item":"coffee"}`, "Added."))
	a := newAgent(t, url)
	turn := handle(t, a, "chat", false, ana, "out of coffee")
	if turn.Reply != "Added." || len(turn.Calls) != 1 || turn.Calls[0].Name != "shopping_items_create" || string(turn.Calls[0].Args) != `{"item":"coffee"}` {
		t.Fatalf("%+v", turn)
	}
	if !strings.Contains(listItems(t, a), `"item":"coffee"`) {
		t.Fatal("the item was not created")
	}
	reqs := f.reqs()
	if reqs[0].Model != "m" || reqs[0].Stream {
		t.Fatal(reqs[0].Model, reqs[0].Stream)
	}
	want := []string{"memory_read", "memory_write", "note_list", "note_read", "note_write", "tool_search", "tool_use"}
	if got := toolNames(reqs[0].Tools); !reflect.DeepEqual(got, want) {
		t.Fatal("registry tools are found on demand, not sent on every round:", got)
	}
	if reqs[0].Tools[0].Type != "function" || last(reqs[1]).ToolName != "shopping_items_create" {
		t.Fatal(reqs[0].Tools[0].Type, last(reqs[1]))
	}
}

func TestMessagesUseOllamasShape(t *testing.T) {
	b, _ := json.Marshal(Message{Role: "user", Content: "hi"})
	if string(b) != `{"role":"user","content":"hi"}` {
		t.Fatal(string(b))
	}
	var m Message
	json.Unmarshal([]byte(`{"role":"assistant","tool_calls":[{"function":{"name":"x","arguments":{"a":1}}}]}`), &m)
	if m.ToolCalls[0].Function.Name != "x" || string(m.ToolCalls[0].Function.Arguments) != `{"a":1}` {
		t.Fatalf("%+v", m)
	}
}

func TestToolErrorsAreFedBackToTheModel(t *testing.T) {
	url, f := serve(t, callThen("expenses_list", `{"fields":"secret"}`, "Sorry."))
	if turn := handle(t, newAgent(t, url), "chat", false, ana, "list"); turn.Reply != "Sorry." {
		t.Fatal(turn.Reply)
	}
	if out := last(f.reqs()[1]).Content; !strings.Contains(out, "error") || !strings.Contains(out, "secret") {
		t.Fatal(out)
	}
}

func TestStopsAfterMaxSteps(t *testing.T) {
	url, f := serve(t, func(chatRequest) Message { return toolCall("shopping_items_list", "{}") })
	turn := handle(t, newAgent(t, url), "chat", false, ana, "loop")
	if len(turn.Calls) != 4 || turn.Reply == "" {
		t.Fatalf("%+v", turn)
	}
	// 4 tool rounds plus one final request without tools to force a text answer.
	if reqs := f.reqs(); len(reqs) != 5 || reqs[4].Tools != nil {
		t.Fatal(len(reqs))
	}
}

func TestHistoryKeepsOnlyUserAndAssistantTextPerChat(t *testing.T) {
	url, f := serve(t, callThen("shopping_items_list", "{}", "Nothing missing."))
	a := newAgent(t, url)
	bob := user("Bob", nil, "pt-BR")
	handle(t, a, "group", false, ana, "what is missing?")
	handle(t, a, "group", false, bob, "and now?")
	handle(t, a, "private", false, bob, "hi")
	reqs := f.reqs()
	if got := roles(reqs[2]); !reflect.DeepEqual(got, []string{"system", "system", "user", "assistant", "user"}) {
		t.Fatal(got)
	}
	if reqs[2].Messages[2].Content != "Ana: what is missing?" || reqs[2].Messages[3].Content != "Nothing missing." {
		t.Fatal(reqs[2].Messages[2:4])
	}
	if got := roles(reqs[4]); !reflect.DeepEqual(got, []string{"system", "system", "user"}) {
		t.Fatal("private does not see the group:", got)
	}
}

func TestCompactsHistoryWithASummary(t *testing.T) {
	url, f := serve(t, func(req chatRequest) Message {
		if req.Tools == nil {
			return text("SUMMARY-1")
		}

		return text("ok")
	})
	a := newAgent(t, url)
	a.MaxHistory, a.Keep = 4, 2
	for _, m := range []string{"msg 0", "msg 1", "msg 2"} {
		handle(t, a, "chat", false, ana, m)
	}
	if s, _ := a.memory.Summary(ctx, "chat"); s != "SUMMARY-1" {
		t.Fatal(s)
	}
	if h, _ := a.memory.History(ctx, "chat"); len(h) > 4 {
		t.Fatal(len(h))
	}
	handle(t, a, "chat", false, ana, "after")
	reqs := f.reqs()
	if !strings.Contains(reqs[len(reqs)-1].Messages[1].Content, "SUMMARY-1") {
		t.Fatal("the summary is in the prompt")
	}
}

func TestAnLLMFailureIsAnErrorLoggedAndNotStored(t *testing.T) {
	logs := capture(t)
	a := newAgent(t, "http://127.0.0.1:9")
	if _, err := a.Handle(ctx, Request{Chat: "chat", Sender: ana, Text: "hi"}); err == nil {
		t.Fatal("no error")
	}
	if h, _ := a.memory.History(ctx, "chat"); len(h) != 0 {
		t.Fatal(h)
	}
	if failed := logs.events("turn failed"); len(failed) != 1 || failed[0]["level"] != "ERROR" {
		t.Fatal(failed)
	}
}

type logs struct{ buf *bytes.Buffer }

// capture sends the logs of one test to a buffer.
func capture(t *testing.T) logs {
	buf := &bytes.Buffer{}
	prev := slog.Default()
	slog.SetDefault(slog.New(slog.NewJSONHandler(buf, nil)))
	t.Cleanup(func() { slog.SetDefault(prev) })

	return logs{buf}
}

func (l logs) events(msg string) []map[string]any {
	var out []map[string]any
	for line := range strings.Lines(l.buf.String()) {
		var e map[string]any
		if json.Unmarshal([]byte(line), &e) == nil && e["msg"] == msg {
			out = append(out, e)
		}
	}

	return out
}

func TestTurnsLLMRoundsAndMemoryWritesAreLogged(t *testing.T) {
	logs := capture(t)
	url, _ := serve(t, callThen("memory_write", `{"content":"- note"}`, "Done."))
	handle(t, newAgent(t, url), "group-1", false, ana, "remember")

	// Logs carry sizes and a keyed hash of the chat, never texts, names or chat ids.
	received := logs.events("message received")
	if len(received) != 1 || received[0]["chat"] != crypto.MAC("group-1")[:12] || received[0]["user"] != 1.0 || received[0]["chars"] != 8.0 {
		t.Fatal(received)
	}
	if !strings.Contains(logs.buf.String(), "llm round") || strings.Contains(logs.buf.String(), "remember") || strings.Contains(logs.buf.String(), "Ana") {
		t.Fatal(logs.buf.String())
	}
	rounds := logs.events("llm round")
	if len(rounds) != 2 || rounds[0]["ms"] == nil {
		t.Fatal(rounds)
	}
	if n := len(logs.events("memory written")); n != 1 {
		t.Fatal(n)
	}
	if sent := logs.events("reply sent"); sent[0]["chars"] != 5.0 || sent[0]["tool_calls"] != 1.0 {
		t.Fatal(sent)
	}
}

func TestVariableContextGoesLastSoThePromptPrefixStaysCacheable(t *testing.T) {
	url, f := serve(t, func(chatRequest) Message { return text("ok") })
	a := newAgent(t, url)
	they := "they"
	handle(t, a, "chat", false, ana, "first")
	handle(t, a, "chat", false, user("Bob", &they, "en"), "second")
	reqs := f.reqs()
	first, second := reqs[0].Messages, reqs[1].Messages
	if !reflect.DeepEqual(first[0], second[0]) || strings.Contains(first[0].Content, "Ana") || strings.Contains(first[0].Content, "pt-BR") {
		t.Fatal("the static system prompt never changes and carries no per-turn data")
	}
	if second[2].Content != "Ana: first" || second[3].Content != "ok" {
		t.Fatal("turn 2 starts with turn 1 as it was sent", second[2:4])
	}
	ctxt := second[len(second)-1].Content
	for _, want := range []string{"sender: Bob", "reply_language: en", "sender_pronouns: they/them", time.Now().Format("2006-01-02")} {
		if !strings.Contains(ctxt, want) {
			t.Error(want, "missing in", ctxt)
		}
	}
	if !strings.HasSuffix(ctxt, "Bob: second") || strings.Contains(first[len(first)-1].Content, "sender_pronouns") {
		t.Fatal("unset pronouns stay out", ctxt)
	}
}

func TestMemoryWritePersistsAndIsInjectedIntoThePrompt(t *testing.T) {
	url, f := serve(t, callThen("memory_write", `{"content":"- Ana calls the market 'mercadinho'"}`, "Noted."))
	a := newAgent(t, url)
	if turn := handle(t, a, "chat", false, ana, "remember that"); turn.Calls[0].Name != "memory_write" {
		t.Fatal(turn.Calls)
	}
	if m := mem(a, "user:1"); m != "- Ana calls the market 'mercadinho'" {
		t.Fatal(m)
	}
	handle(t, a, "chat", false, ana, "again")
	reqs := f.reqs()
	if !strings.Contains(reqs[len(reqs)-1].Messages[1].Content, "mercadinho") {
		t.Fatal("memory not in the prompt")
	}
}

func TestMemoryReadReturnsTheMemory(t *testing.T) {
	url, f := serve(t, callThen("memory_read", "{}", "ok"))
	a := newAgent(t, url)
	a.memory.Write(ctx, "user:2", "- Bob pays the internet bill")
	handle(t, a, "chat", false, user("Bob", nil, "pt-BR"), "what do you know?")
	if out := last(f.reqs()[1]); out.ToolName != "memory_read" || !strings.Contains(out.Content, "internet bill") {
		t.Fatal(out)
	}
}

func TestNoteWriteCreatesANoteTheMemoryCanLink(t *testing.T) {
	url, _ := serve(t, func(req chatRequest) Message {
		switch toolsDone(req) {
		case 0:
			return toolCall("note_write", `{"slug":"market","content":"# Markets\nBig market = Assai"}`)
		case 1:
			return toolCall("memory_write", `{"content":"- Market names: [[market]]"}`)
		}

		return text("Noted.")
	})
	a := newAgent(t, url)
	handle(t, a, "chat", false, ana, "the big market is Assai")
	if n, _ := a.memory.Note(ctx, "user:1", "market"); n != "# Markets\nBig market = Assai" {
		t.Fatal(n)
	}
	if m := mem(a, "user:1"); m != "- Market names: [[market]]" {
		t.Fatal(m)
	}
}

func TestMemoryWriteRejectsLinksToMissingNotes(t *testing.T) {
	url, f := serve(t, callThen("memory_write", `{"content":"- see [[nowhere]]"}`, "ok"))
	a := newAgent(t, url)
	handle(t, a, "chat", false, ana, "remember")
	if m := mem(a, "user:1"); m != "" {
		t.Fatal(m)
	}
	if out := last(f.reqs()[1]).Content; !strings.Contains(out, "nowhere") || !strings.Contains(out, "note_write") {
		t.Fatal(out)
	}
}

func TestNoteListAndReadReturnNotes(t *testing.T) {
	url, f := serve(t, func(req chatRequest) Message {
		switch toolsDone(req) {
		case 0:
			return toolCall("note_list", "{}")
		case 1:
			return toolCall("note_read", `{"slug":"bills"}`)
		}

		return text("ok")
	})
	a := newAgent(t, url)
	a.memory.WriteNote(ctx, "user:2", "bills", "# Bills\nInternet: Bob")
	handle(t, a, "chat", false, user("Bob", nil, "pt-BR"), "what bills?")
	reqs := f.reqs()
	if out := last(reqs[1]).Content; !strings.Contains(out, "bills") || !strings.Contains(out, "# Bills") {
		t.Fatal(out)
	}
	if out := last(reqs[2]).Content; !strings.Contains(out, "Internet: Bob") {
		t.Fatal(out)
	}
}

func TestCompactionRunsAMaintenanceRoundThatSavesNotesAndRefactorsMemory(t *testing.T) {
	url, f := serve(t, func(req chatRequest) Message {
		switch {
		case req.Messages[0].Content == maintainPrompt:
			switch toolsDone(req) {
			case 0:
				return toolCall("note_write", `{"slug":"people","content":"# People\nAna is vegan"}`)
			case 1:
				return toolCall("memory_write", `{"content":"- Household: [[people]]"}`)
			}

			return text("done")
		case req.Tools != nil:
			return text("ok")
		}

		return text("SUMMARY")
	})
	a := newAgent(t, url)
	a.MaxHistory, a.Keep = 4, 2
	a.memory.Write(ctx, "user:1", "- Ana is vegan (long detail that belongs in a note)")
	for _, m := range []string{"I am vegan", "msg 0", "msg 1"} {
		handle(t, a, "chat", false, ana, m)
	}
	i := slices.IndexFunc(f.reqs(), func(r chatRequest) bool { return r.Messages[0].Content == maintainPrompt })
	if i < 0 {
		t.Fatal("no maintenance round ran")
	}
	maint := f.reqs()[i]
	if got := toolNames(maint.Tools); !reflect.DeepEqual(got, []string{"memory_read", "memory_write", "note_list", "note_read", "note_write"}) {
		t.Fatal(got)
	}
	if in := maint.Messages[1].Content; !strings.Contains(in, "Ana: I am vegan") || !strings.Contains(in, "long detail") {
		t.Fatal("folded turns and the current memory are shown:", in)
	}
	if n, _ := a.memory.Note(ctx, "user:1", "people"); n != "# People\nAna is vegan" {
		t.Fatal(n)
	}
	if m := mem(a, "user:1"); m != "- Household: [[people]]" {
		t.Fatal(m)
	}
}

func TestToolSearchRanksRegexMatchesByScore(t *testing.T) {
	a := newAgent(t, "")
	names := func(hits []hit) []string {
		var n []string
		for _, h := range hits {
			n = append(n, h.Name)
		}

		return n
	}
	hits := a.search("bill", 5)
	if len(hits) != 5 {
		t.Fatal("limit respected", names(hits))
	}
	for i, h := range hits {
		if !strings.Contains(h.Name, "bill") || i > 0 && h.Score > hits[i-1].Score {
			t.Fatal("name matches rank above description-only ones, by score", hits)
		}
	}
	if got := a.search("bills_create", 3); got[0].Name != "bills_create" {
		t.Fatal("an exact name wins", names(got))
	}
	if got := names(a.search("^pots_(move|list)$", 5)); !reflect.DeepEqual(got, []string{"pots_list", "pots_move"}) {
		t.Fatal("a real regex", got)
	}
	if len(a.search("((", 5)) != 0 || len(a.search("zzzz-nothing", 5)) != 0 {
		t.Fatal("a broken pattern is matched literally")
	}
}

func TestToolSearchGivesSchemasAndToolUseRunsTheRegistryTool(t *testing.T) {
	url, f := serve(t, func(req chatRequest) Message {
		switch toolsDone(req) {
		case 0:
			return toolCall("tool_search", `{"query":"^shopping_items_create$"}`)
		case 1:
			return toolCall("tool_use", `{"name":"shopping_items_create","arguments":{"item":"coffee"}}`)
		}

		return text("Added.")
	})
	a := newAgent(t, url)
	turn := handle(t, a, "chat", false, ana, "out of coffee")
	if turn.Reply != "Added." || turn.Calls[1].Name != "shopping_items_create" || string(turn.Calls[1].Args) != `{"item":"coffee"}` {
		t.Fatalf("the call is recorded as the tool that ran: %+v", turn)
	}
	if !strings.Contains(listItems(t, a), `"item":"coffee"`) {
		t.Fatal("not created")
	}
	var fetched []struct {
		Name       string
		Parameters struct{ Properties map[string]any }
	}
	json.Unmarshal([]byte(last(f.reqs()[1]).Content), &fetched)
	if fetched[0].Name != "shopping_items_create" || fetched[0].Parameters.Properties["item"] == nil {
		t.Fatal("each hit carries its input schema", fetched)
	}
}

func TestGroupMemoryIsSharedAndPrivateMemoryFollowsItsOwner(t *testing.T) {
	url, f := serve(t, func(req chatRequest) Message {
		if !strings.HasSuffix(last(req).Content, "Ana: remember") && toolsDone(req) == 0 {
			return text("ok")
		}
		switch toolsDone(req) {
		case 0:
			return toolCall("memory_write", `{"scope":"group","content":"- Internet: split 50/50"}`)
		case 1:
			return toolCall("memory_write", `{"scope":"user","content":"- Ana likes round numbers"}`)
		}

		return text("Noted.")
	})
	a := newAgent(t, url)
	bob := user("Bob", nil, "pt-BR")
	handle(t, a, "g1", true, ana, "remember")
	if mem(a, "group:g1") != "- Internet: split 50/50" || mem(a, "user:1") != "- Ana likes round numbers" {
		t.Fatal(mem(a, "group:g1"), mem(a, "user:1"))
	}
	handle(t, a, "g1", true, bob, "hi")
	handle(t, a, "dm-bob", false, bob, "hi")
	handle(t, a, "g2", true, ana, "hi")
	reqs := f.reqs()
	sent := func(i int) string { b, _ := json.Marshal(reqs[i].Messages); return string(b) }
	// Requests 0-2 are Ana's turn; then Bob in g1, Bob in private, Ana in g2.
	if !strings.Contains(sent(3), "split 50/50") || strings.Contains(sent(3), "round numbers") || !strings.Contains(sent(3), "chat: group") {
		t.Fatal("the group sees its memory but not Ana's private one")
	}
	if strings.Contains(sent(4), "split 50/50") || !strings.Contains(sent(4), "chat: private") {
		t.Fatal("private chats never see group memory")
	}
	if !strings.Contains(sent(5), "round numbers") || strings.Contains(sent(5), "split 50/50") {
		t.Fatal("Ana's private memory follows her; g1's memory stays in g1")
	}
}

func TestPhotosReachTheModelButOnlyAMarkerIsStored(t *testing.T) {
	url, f := serve(t, func(chatRequest) Message { return text("ok") })
	a := newAgent(t, url)
	for _, caption := range []string{" ", "mercado"} {
		if _, err := a.Handle(ctx, Request{Chat: "chat", Sender: ana, Text: caption, Image: []byte("fake-jpeg")}); err != nil {
			t.Fatal(err)
		}
	}
	reqs := f.reqs()
	first := last(reqs[0])
	if len(first.Images) != 1 || string(first.Images[0]) != "fake-jpeg" || !strings.HasSuffix(first.Content, "Ana: [photo]") {
		t.Fatalf("%+v", first)
	}
	if h := reqs[1].Messages[2]; h.Content != "Ana: [photo]" || h.Images != nil {
		t.Fatal("images are never stored", h)
	}
	if !strings.HasSuffix(last(reqs[1]).Content, "Ana: mercado [photo]") {
		t.Fatal(last(reqs[1]).Content)
	}
}

func TestTheGroupScopeDoesNotExistInPrivateChats(t *testing.T) {
	url, f := serve(t, callThen("memory_write", `{"scope":"group","content":"- x"}`, "ok"))
	a := newAgent(t, url)
	handle(t, a, "dm", false, ana, "remember")
	if mem(a, "user:1") != "" || mem(a, "group:dm") != "" {
		t.Fatal("written")
	}
	if out := last(f.reqs()[1]).Content; !strings.Contains(out, "group chat") {
		t.Fatal(out)
	}
}
