package handler_test

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"testing/fstest"

	"chatice/src/internal/agent"
	"chatice/src/internal/chat"
	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/handler"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func init() {
	crypto.SetKey("test key")
	slog.SetDefault(slog.New(slog.NewTextHandler(io.Discard, nil)))
}

var ctx = context.Background()

type obj = map[string]any

type noAgent struct{}

func (noAgent) Handle(context.Context, agent.Request) (agent.Turn, error) { return agent.Turn{}, nil }

type outbox struct{ to, text string }

func (o *outbox) Send(_ context.Context, to, text string) error {
	o.to, o.text = to, text

	return nil
}

type kit struct {
	t        *testing.T
	h        http.Handler
	accounts *service.Accounts
	oauth    *service.OAuth
	chat     *chat.Service
	settings *service.Settings
	fake     *fakes
}

// fakes stand in for the AI check and the Bot API.
type fakes struct {
	// ai is the one the agent uses; checked the last one asked a question.
	ai      domain.AI
	checked domain.AI
	aiErr   error
	tgErr   error
	// token is what the bot runs with; "" when stopped.
	token string
}

func newKit(t *testing.T, publicURL string) kit {
	t.Helper()
	db, err := database.Open(ctx, ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	accounts := service.NewAccounts(repository.NewAccounts(db))
	oauth := service.NewOAuth(repository.NewOAuth(db))
	c := chat.New(noAgent{}, accounts, nil)
	settings := service.NewSettings(repository.NewSettings(db))
	f := &fakes{}
	app := fstest.MapFS{"index.html": {Data: []byte("<html>app</html>")}, "assets/app-1a2b.js": {Data: []byte("js")}}
	h := handler.New(handler.Deps{Accounts: accounts, OAuth: oauth, Chat: c, Settings: settings, PublicURL: publicURL, App: app,
		Tools: service.NewTools(service.NewHousehold(repository.NewHousehold(db))),
		CheckAI: func(_ context.Context, ai domain.AI) error {
			f.checked = ai

			return f.aiErr
		},
		UseAI: func(ai domain.AI) error {
			f.ai = ai

			return nil
		},
		UseTelegram: func(_ context.Context, token string) (string, error) {
			if f.tgErr != nil {
				return "", f.tgErr
			}
			f.token = token

			return "chatice_bot", nil
		}})

	return kit{t, h, accounts, oauth, c, settings, f}
}

// req is a request; body is JSON unless it is a string (sent as a form).
type req struct {
	method, path string
	body         any
	cookie       string
	header       http.Header
}

func (k kit) send(r req) *httptest.ResponseRecorder {
	k.t.Helper()
	var body io.Reader
	contentType := "application/json"
	switch b := r.body.(type) {
	case nil:
	case string:
		body, contentType = strings.NewReader(b), "application/x-www-form-urlencoded"
	default:
		raw, _ := json.Marshal(b)
		body = strings.NewReader(string(raw))
	}
	hr := httptest.NewRequest(r.method, r.path, body)
	hr.Header.Set("Content-Type", contentType)
	for name, values := range r.header {
		hr.Header[name] = values
	}
	if r.cookie != "" {
		hr.Header.Set("Cookie", r.cookie)
	}
	w := httptest.NewRecorder()
	k.h.ServeHTTP(w, hr)

	return w
}

func decodeBody(w *httptest.ResponseRecorder) obj {
	var v obj
	json.Unmarshal(w.Body.Bytes(), &v)

	return v
}

func expect(t *testing.T, w *httptest.ResponseRecorder, status int) obj {
	t.Helper()
	if w.Code != status {
		t.Fatalf("status %d, want %d: %s", w.Code, status, w.Body)
	}

	return decodeBody(w)
}

// member creates a household user with a password and signs them in; it returns the cookie.
func (k kit) member(username, name string) (domain.User, string) {
	k.t.Helper()
	u, err := k.accounts.CreateUser(ctx, domain.NewUser{Username: username, DisplayName: name, Locale: "pt-BR"})
	if err != nil {
		k.t.Fatal(err)
	}
	if err := k.accounts.SetPassword(ctx, u.ID, "password-"+username); err != nil {
		k.t.Fatal(err)
	}

	return u, k.login(username, "password-"+username)
}

// admin runs the first-visit setup and returns the admin's cookie.
func (k kit) admin() string {
	k.t.Helper()
	w := k.send(req{method: "POST", path: "/api/setup", body: obj{"username": "root", "display_name": "Root", "locale": "en", "password": "password-root"}})
	expect(k.t, w, http.StatusCreated)
	c := w.Result().Cookies()[0]

	return c.Name + "=" + c.Value
}

func (k kit) login(username, password string) string {
	k.t.Helper()
	w := k.send(req{method: "POST", path: "/api/login", body: obj{"username": username, "password": password}})
	expect(k.t, w, http.StatusOK)
	c := w.Result().Cookies()[0]

	return c.Name + "=" + c.Value
}

func TestLoginSetsAHardenedSessionCookie(t *testing.T) {
	k := newKit(t, "http://localhost:3000")
	ana, _ := k.member("ana", "Ana")
	w := k.send(req{method: "POST", path: "/api/login", body: obj{"username": " ANA ", "password": "password-ana"}})
	expect(t, w, http.StatusOK)
	set := w.Header().Get("Set-Cookie")
	for _, want := range []string{"__Host-chatice=", "Path=/", "HttpOnly", "Secure", "SameSite=Strict", "Max-Age=2592000"} {
		if !strings.Contains(set, want) {
			t.Errorf("%s missing in %s", want, set)
		}
	}
	cookie := strings.Split(set, ";")[0]
	if who := expect(t, k.send(req{method: "GET", path: "/api/session", cookie: cookie}), http.StatusOK); who["user"].(obj)["id"] != float64(ana.ID) {
		t.Fatal(who)
	}
	wrong := k.send(req{method: "POST", path: "/api/login", body: obj{"username": "ana", "password": "nope-nope"}})
	expect(t, wrong, http.StatusUnauthorized)
	if wrong.Header().Get("Set-Cookie") != "" {
		t.Fatal("no cookie on a failed login")
	}
	expect(t, k.send(req{method: "GET", path: "/api/session"}), http.StatusUnauthorized)
}

func TestPlainHTTPOnANonLocalHostUsesANonSecureCookieThatStillWorks(t *testing.T) {
	k := newKit(t, "http://box.tailnet.ts.net:3000")
	_, cookie := k.member("ana", "Ana")
	if !strings.HasPrefix(cookie, "chatice=") {
		t.Fatal(cookie)
	}
	expect(t, k.send(req{method: "GET", path: "/api/session", cookie: cookie}), http.StatusOK)
}

func TestLogoutKillsTheSession(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	_, cookie := k.member("ana", "Ana")
	w := k.send(req{method: "POST", path: "/api/logout", cookie: cookie})
	expect(t, w, http.StatusNoContent)
	if !strings.Contains(w.Header().Get("Set-Cookie"), "Max-Age=0") {
		t.Fatal("the cookie is cleared", w.Header())
	}
	expect(t, k.send(req{method: "GET", path: "/api/session", cookie: cookie}), http.StatusUnauthorized)
}

func TestCrossSiteWritesAreForbidden(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	_, cookie := k.member("ana", "Ana")
	item := obj{"item": "coffee"}
	cross := http.Header{"Sec-Fetch-Site": {"cross-site"}}
	expect(t, k.send(req{method: "POST", path: "/api/shopping_items", body: item, cookie: cookie, header: cross}), http.StatusForbidden)
	foreign := http.Header{"Origin": {"https://evil.example"}}
	expect(t, k.send(req{method: "POST", path: "/api/shopping_items", body: item, cookie: cookie, header: foreign}), http.StatusForbidden)
	same := http.Header{"Sec-Fetch-Site": {"same-origin"}, "Origin": {"http://example.com"}}
	expect(t, k.send(req{method: "POST", path: "/api/shopping_items", body: item, cookie: cookie, header: same}), http.StatusCreated)
	reg := obj{"redirect_uris": []string{"https://a.example/cb"}}
	expect(t, k.send(req{method: "POST", path: "/oauth/register", body: reg, header: cross}), http.StatusCreated)
}

func TestHouseholdAPIIsRESTOverTheTools(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	_, cookie := k.member("ana", "Ana")
	expect(t, k.send(req{method: "GET", path: "/api/shopping_items"}), http.StatusUnauthorized)

	w := k.send(req{method: "POST", path: "/api/shopping_items", body: obj{"item": "coffee"}, cookie: cookie})
	created := expect(t, w, http.StatusCreated)["data"].(obj)
	if loc := w.Header().Get("Location"); loc != "/api/shopping_items/1" || created["item"] != "coffee" {
		t.Fatal(loc, created)
	}
	k.send(req{method: "POST", path: "/api/shopping_items", body: obj{"item": "rice"}, cookie: cookie})
	page := expect(t, k.send(req{method: "GET", path: "/api/shopping_items?search=cof&per_page=5&status=pending", cookie: cookie}), http.StatusOK)
	if page["total"] != 1.0 || page["per_page"] != 5.0 {
		t.Fatal(page)
	}
	updated := expect(t, k.send(req{method: "PATCH", path: "/api/shopping_items/1", body: obj{"status": "bought", "price": 12.9}, cookie: cookie}), http.StatusOK)
	if updated["data"].(obj)["status"] != "bought" {
		t.Fatal(updated)
	}
	expect(t, k.send(req{method: "DELETE", path: "/api/shopping_items/1", cookie: cookie}), http.StatusNoContent)
	expect(t, k.send(req{method: "DELETE", path: "/api/shopping_items/1", cookie: cookie}), http.StatusNotFound)
	expect(t, k.send(req{method: "GET", path: "/api/nothing", cookie: cookie}), http.StatusNotFound)
	expect(t, k.send(req{method: "GET", path: "/api/shopping_items?per_page=many", cookie: cookie}), http.StatusBadRequest)
	expect(t, k.send(req{method: "POST", path: "/api/shopping_items", body: "not json", cookie: cookie}), http.StatusBadRequest)
	bad := expect(t, k.send(req{method: "POST", path: "/api/expenses", body: obj{"amount": "lots"}, cookie: cookie}), http.StatusUnprocessableEntity)
	if len(bad["errors"].([]any)) != 1 {
		t.Fatal(bad)
	}

	expect(t, k.send(req{method: "POST", path: "/api/pots", body: obj{"name": "Cofrinho"}, cookie: cookie}), http.StatusCreated)
	expect(t, k.send(req{method: "POST", path: "/api/pots/1/move", body: obj{"amount": 100}, cookie: cookie}), http.StatusOK)
	expect(t, k.send(req{method: "POST", path: "/api/pots/1/move", body: obj{"amount": -500}, cookie: cookie}), http.StatusConflict)

	expect(t, k.send(req{method: "POST", path: "/api/fixed_bills", body: obj{"name": "Internet", "amount": 100, "due_day": 10}, cookie: cookie}), http.StatusCreated)
	month := domain.ThisMonth()
	expect(t, k.send(req{method: "PUT", path: "/api/fixed_bills/1/months/" + month, body: obj{"paid": true}, cookie: cookie}), http.StatusOK)
	expect(t, k.send(req{method: "PUT", path: "/api/wishes/1/months/" + month, body: obj{"paid": true}, cookie: cookie}), http.StatusNotFound)
	overview := expect(t, k.send(req{method: "GET", path: "/api/overview?month=" + month, cookie: cookie}), http.StatusOK)
	if overview["month"] != month {
		t.Fatal(overview)
	}
	expect(t, k.send(req{method: "GET", path: "/api/report", cookie: cookie}), http.StatusOK)
	if people := k.send(req{method: "GET", path: "/api/people", cookie: cookie}); strings.TrimSpace(people.Body.String()) != `["Ana"]` {
		t.Fatal(people.Body)
	}
}

func TestProfileUpdatesAndConfirmsTheTelegramPhone(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	ana, cookie := k.member("ana", "Ana")
	p := expect(t, k.send(req{method: "GET", path: "/api/profile", cookie: cookie}), http.StatusOK)
	if ch := p["channels"].([]any)[0].(obj); ch["name"] != "telegram" || ch["on"] != false {
		t.Fatal(p)
	}
	p = expect(t, k.send(req{method: "PUT", path: "/api/profile", body: obj{"display_name": "Ana Maria", "locale": "en", "pronouns": "she"}, cookie: cookie}), http.StatusOK)
	if u := p["user"].(obj); u["display_name"] != "Ana Maria" || u["locale"] != "en" || u["pronouns"] != "she" {
		t.Fatal(u)
	}
	expect(t, k.send(req{method: "PUT", path: "/api/profile", body: obj{"display_name": "Ana", "locale": "en", "pronouns": "xe"}, cookie: cookie}), http.StatusUnprocessableEntity)
	expect(t, k.send(req{method: "PUT", path: "/api/profile/phones/telegram", body: obj{"phone": "abc"}, cookie: cookie}), http.StatusUnprocessableEntity)
	expect(t, k.send(req{method: "PUT", path: "/api/profile/phones/fax", body: obj{"phone": "5511987654321"}, cookie: cookie}), http.StatusUnprocessableEntity)
	p = expect(t, k.send(req{method: "PUT", path: "/api/profile/phones/telegram", body: obj{"phone": "(11) 98765-4321"}, cookie: cookie}), http.StatusOK)
	if c := p["contacts"].([]any)[0].(obj); c["verified"] != false || !strings.HasSuffix(c["phone"].(string), "11987654321") {
		t.Fatal(c)
	}

	code := func() string {
		return expect(t, k.send(req{method: "POST", path: "/api/profile/phones/telegram/code", cookie: cookie}), http.StatusOK)["status"].(string)
	}
	if s := code(); s != "channel_off" {
		t.Fatal(s)
	}
	out := &outbox{}
	k.chat.Register(domain.Telegram, out)
	if s := code(); s != "share_phone" {
		t.Fatal(s)
	}
	k.accounts.ShareChat(ctx, domain.Telegram, "5511987654321", "777")
	if s := code(); s != "code_sent" || out.to != "777" {
		t.Fatal(s, out)
	}
	if s := code(); s != "code_wait" {
		t.Fatal(s)
	}
	expect(t, k.send(req{method: "POST", path: "/api/profile/phones/telegram/confirm", body: obj{"code": "000000x"}, cookie: cookie}), http.StatusUnprocessableEntity)
	digits := strings.Map(func(r rune) rune {
		if r >= '0' && r <= '9' {
			return r
		}

		return -1
	}, out.text)
	p = expect(t, k.send(req{method: "POST", path: "/api/profile/phones/telegram/confirm", body: obj{"code": digits}, cookie: cookie}), http.StatusOK)
	if p["contacts"].([]any)[0].(obj)["verified"] != true {
		t.Fatal(p)
	}
	if u, err := k.accounts.Sender(ctx, domain.Telegram, "777"); err != nil || u.ID != ana.ID {
		t.Fatal("the bot now knows Ana", err)
	}
}

func TestPasswordChangeRequiresTheCurrentPassword(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	_, cookie := k.member("ana", "Ana")
	other := k.login("ana", "password-ana")
	expect(t, k.send(req{method: "PUT", path: "/api/profile/password", body: obj{"current": "wrong-one", "new": "brand-new-pass"}, cookie: cookie}), http.StatusForbidden)
	expect(t, k.send(req{method: "PUT", path: "/api/profile/password", body: obj{"current": "password-ana", "new": "short"}, cookie: cookie}), http.StatusUnprocessableEntity)
	expect(t, k.send(req{method: "PUT", path: "/api/profile/password", body: obj{"current": "password-ana", "new": "brand-new-pass"}, cookie: cookie}), http.StatusNoContent)
	expect(t, k.send(req{method: "GET", path: "/api/session", cookie: cookie}), http.StatusOK)
	expect(t, k.send(req{method: "GET", path: "/api/session", cookie: other}), http.StatusUnauthorized)
	k.login("ana", "brand-new-pass")
}

func TestTheFirstVisitSetsUpTheAdminOnce(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	if s := expect(t, k.send(req{method: "GET", path: "/api/setup"}), http.StatusOK); s["needed"] != true {
		t.Fatal(s)
	}
	short := obj{"username": "root", "display_name": "Root", "locale": "en", "password": "short"}
	expect(t, k.send(req{method: "POST", path: "/api/setup", body: short}), http.StatusUnprocessableEntity)
	admin := k.admin()
	who := expect(t, k.send(req{method: "GET", path: "/api/session", cookie: admin}), http.StatusOK)
	if u, _ := who["user"].(obj); u["admin"] != true || u["username"] != "root" {
		t.Fatal(who)
	}
	if s := expect(t, k.send(req{method: "GET", path: "/api/setup"}), http.StatusOK); s["needed"] != false {
		t.Fatal(s)
	}
	again := obj{"username": "eve", "display_name": "Eve", "locale": "en", "password": "password-eve"}
	expect(t, k.send(req{method: "POST", path: "/api/setup", body: again}), http.StatusConflict)
}

func TestOnlyAdminsReachTheAdminArea(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	admin := k.admin()
	_, user := k.member("ana", "Ana")
	expect(t, k.send(req{method: "GET", path: "/api/admin/users"}), http.StatusUnauthorized)
	expect(t, k.send(req{method: "GET", path: "/api/admin/users", cookie: user}), http.StatusForbidden)
	expect(t, k.send(req{method: "GET", path: "/api/admin/settings", cookie: user}), http.StatusForbidden)
	expect(t, k.send(req{method: "GET", path: "/api/admin/users", cookie: admin}), http.StatusOK)
	expect(t, k.send(req{method: "GET", path: "/api/shopping_items", cookie: admin}), http.StatusOK)
}

func TestAdminCreatesAndDeletesUsers(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	admin := k.admin()
	bob := obj{"username": "bob", "display_name": "Bob", "locale": "en", "pronouns": "he", "password": "password-bob", "telegram": "11912345678"}
	created := expect(t, k.send(req{method: "POST", path: "/api/admin/users", body: bob, cookie: admin}), http.StatusCreated)
	if created["pronouns"] != "he" || created["admin"] != false {
		t.Fatal("the reply is the user as saved:", created)
	}
	expect(t, k.send(req{method: "POST", path: "/api/admin/users", body: bob, cookie: admin}), http.StatusConflict)
	short := obj{"username": "carol", "display_name": "Carol", "locale": "en", "password": "short"}
	expect(t, k.send(req{method: "POST", path: "/api/admin/users", body: short, cookie: admin}), http.StatusUnprocessableEntity)
	var members []obj
	json.Unmarshal(k.send(req{method: "GET", path: "/api/admin/users", cookie: admin}).Body.Bytes(), &members)
	if len(members) != 2 || members[0]["username"] != "bob" || len(members[0]["contacts"].([]any)) != 1 {
		t.Fatal("no half-made carol; bob with his phone:", members)
	}
	bobCookie := k.login("bob", "password-bob")
	path := fmt.Sprintf("/api/admin/users/%v", created["id"])
	expect(t, k.send(req{method: "DELETE", path: path, cookie: admin}), http.StatusNoContent)
	expect(t, k.send(req{method: "DELETE", path: path, cookie: admin}), http.StatusNotFound)
	expect(t, k.send(req{method: "GET", path: "/api/session", cookie: bobCookie}), http.StatusUnauthorized)
	expect(t, k.send(req{method: "DELETE", path: fmt.Sprintf("/api/admin/users/%v", members[1]["id"]), cookie: admin}), http.StatusConflict)
}

func TestTheAdminSetsTheAIAndTheBotTokenWhichAreNeverShown(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	admin := k.admin()
	s := expect(t, k.send(req{method: "GET", path: "/api/admin/settings", cookie: admin}), http.StatusOK)
	providers, _ := s["providers"].([]any)
	if len(providers) == 0 || providers[0].(obj)["id"] != "ollama" || len(s["ais"].([]any)) != 0 || s["telegram"].(obj)["token_hint"] != "" {
		t.Fatal(s)
	}
	defaultModel := providers[0].(obj)["model"]

	k.fake.aiErr = errors.New("unauthorized")
	expect(t, k.send(req{method: "POST", path: "/api/admin/ais", cookie: admin, body: obj{"provider": "ollama", "api_key": "bad"}}), http.StatusUnprocessableEntity)
	if ais, _ := k.settings.AIs(ctx); len(ais.List) != 0 {
		t.Fatal("an AI that did not answer is not kept:", ais)
	}
	k.fake.aiErr = nil
	key := "sk-0f3c9a7be21d4c55a1e2-8R6R"
	expect(t, k.send(req{method: "POST", path: "/api/admin/ais", cookie: admin, body: obj{"provider": "ollama", "api_key": key}}), http.StatusOK)
	if k.fake.ai.Model != defaultModel || k.fake.ai.APIKey != key {
		t.Fatal("the first AI is checked and used; a blank model is the provider's default:", k.fake.ai)
	}
	expect(t, k.send(req{method: "POST", path: "/api/admin/ais", cookie: admin, body: obj{"provider": "ollama", "model": "qwen", "api_key": "sk-other-key-1234567"}}), http.StatusOK)
	if k.fake.ai.Model != defaultModel || k.fake.checked.Model != "qwen" {
		t.Fatal("another AI is checked but the agent keeps the active one:", k.fake.ai, k.fake.checked)
	}
	w := k.send(req{method: "GET", path: "/api/admin/settings", cookie: admin})
	s = expect(t, w, http.StatusOK)
	ais := s["ais"].([]any)
	first, second := ais[0].(obj), ais[1].(obj)
	if first["active"] != true || second["active"] != false || first["key_hint"] != "8R6R" || strings.Contains(w.Body.String(), key) {
		t.Fatal(w.Body)
	}
	expect(t, k.send(req{method: "PUT", path: "/api/admin/ais/active", body: obj{"id": second["id"]}, cookie: admin}), http.StatusOK)
	if k.fake.ai.Model != "qwen" {
		t.Fatal("marking an AI switches the agent to it:", k.fake.ai)
	}
	expect(t, k.send(req{method: "DELETE", path: fmt.Sprintf("/api/admin/ais/%v", second["id"]), cookie: admin}), http.StatusConflict)
	expect(t, k.send(req{method: "DELETE", path: fmt.Sprintf("/api/admin/ais/%v", first["id"]), cookie: admin}), http.StatusOK)
	expect(t, k.send(req{method: "PUT", path: "/api/admin/ais/active", body: obj{"id": 99}, cookie: admin}), http.StatusNotFound)
	expect(t, k.send(req{method: "POST", path: "/api/admin/ais", cookie: admin, body: obj{"provider": "nope", "api_key": "x"}}), http.StatusUnprocessableEntity)

	k.fake.tgErr = errors.New("telegram error: Unauthorized")
	expect(t, k.send(req{method: "PUT", path: "/api/admin/telegram", cookie: admin, body: obj{"token": "BAD"}}), http.StatusUnprocessableEntity)
	k.fake.tgErr = nil
	expect(t, k.send(req{method: "PUT", path: "/api/admin/telegram", cookie: admin, body: obj{"token": " "}}), http.StatusUnprocessableEntity)
	token := "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"
	expect(t, k.send(req{method: "PUT", path: "/api/admin/telegram", cookie: admin, body: obj{"token": token}}), http.StatusOK)
	w = k.send(req{method: "GET", path: "/api/admin/settings", cookie: admin})
	tg := expect(t, w, http.StatusOK)["telegram"].(obj)
	if tg["token_hint"] != "Dsaw" || tg["bot"] != "chatice_bot" || tg["enabled"] != true || strings.Contains(w.Body.String(), token) {
		t.Fatal(w.Body)
	}
	if k.fake.token != token {
		t.Fatal("the bot runs with the new token:", k.fake.token)
	}

	expect(t, k.send(req{method: "PUT", path: "/api/admin/telegram/enabled", cookie: admin, body: obj{"enabled": false}}), http.StatusOK)
	if bot, _ := k.settings.Telegram(ctx); !bot.Off || bot.Token != token || k.fake.token != "" {
		t.Fatal("switched off: the bot stops, the token stays:", bot, k.fake.token)
	}
	tg = expect(t, k.send(req{method: "PUT", path: "/api/admin/telegram/enabled", cookie: admin, body: obj{"enabled": true}}), http.StatusOK)["telegram"].(obj)
	if tg["enabled"] != true || k.fake.token != token {
		t.Fatal("switched back on with the saved token:", tg, k.fake.token)
	}
}

func TestTheBotSwitchNeedsAToken(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	admin := k.admin()
	expect(t, k.send(req{method: "PUT", path: "/api/admin/telegram/enabled", cookie: admin, body: obj{"enabled": true}}), http.StatusConflict)
}

func TestTheAppIsServedForEveryOtherPath(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	for _, path := range []string{"/", "/shopping/3", "/oauth/authorize?client_id=x"} {
		if w := k.send(req{method: "GET", path: path}); w.Code != http.StatusOK || w.Body.String() != "<html>app</html>" || w.Header().Get("Cache-Control") != "no-cache" {
			t.Fatal(path, w.Code, w.Body)
		}
	}
	if w := k.send(req{method: "GET", path: "/assets/app-1a2b.js"}); w.Body.String() != "js" || !strings.Contains(w.Header().Get("Cache-Control"), "immutable") {
		t.Fatal(w.Header())
	}
	expect(t, k.send(req{method: "GET", path: "/api/a/b/c"}), http.StatusNotFound)
}

// OAuth and MCP

const verifier = "a-very-long-pkce-code-verifier-with-enough-entropy-0123456789"

func challenge() string {
	sum := sha256.Sum256([]byte(verifier))

	return base64.RawURLEncoding.EncodeToString(sum[:])
}

func TestOAuthMetadataIsPublished(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	as := expect(t, k.send(req{method: "GET", path: "/.well-known/oauth-authorization-server"}), http.StatusOK)
	if as["issuer"] != "https://chatice.example" || as["token_endpoint"] != "https://chatice.example/oauth/token" {
		t.Fatal(as)
	}
	for _, path := range []string{"/.well-known/oauth-protected-resource", "/.well-known/oauth-protected-resource/mcp"} {
		if pr := expect(t, k.send(req{method: "GET", path: path}), http.StatusOK); pr["resource"] != "https://chatice.example/mcp" {
			t.Fatal(pr)
		}
	}
}

// authorize registers a client and runs Ana's consent; it returns the client id and the
// redirect the browser follows.
func (k kit) authorize(cookie string, approve bool) (string, *url.URL) {
	k.t.Helper()
	reg := expect(k.t, k.send(req{method: "POST", path: "/oauth/register", body: obj{"client_name": "GPT", "redirect_uris": []string{"https://a.example/cb"}}}), http.StatusCreated)
	clientID := reg["client_id"].(string)
	q := url.Values{"response_type": {"code"}, "client_id": {clientID}, "redirect_uri": {"https://a.example/cb"},
		"code_challenge": {challenge()}, "code_challenge_method": {"S256"}, "state": {"xyz"}}
	expect(k.t, k.send(req{method: "GET", path: "/api/oauth/authorize?" + q.Encode()}), http.StatusUnauthorized)
	if c := expect(k.t, k.send(req{method: "GET", path: "/api/oauth/authorize?" + q.Encode(), cookie: cookie}), http.StatusOK); c["client_name"] != "GPT" {
		k.t.Fatal(c)
	}
	decision := obj{"approve": approve}
	for key := range q {
		decision[key] = q.Get(key)
	}
	out := expect(k.t, k.send(req{method: "POST", path: "/api/oauth/authorize", body: decision, cookie: cookie}), http.StatusOK)
	to, err := url.Parse(out["redirect"].(string))
	if err != nil || to.Host != "a.example" || to.Query().Get("state") != "xyz" {
		k.t.Fatal(out)
	}

	return clientID, to
}

func (k kit) token(form url.Values) *httptest.ResponseRecorder {
	return k.send(req{method: "POST", path: "/oauth/token", body: form.Encode(), header: http.Header{"Sec-Fetch-Site": {"cross-site"}}})
}

func TestAuthorizationRequestsAreCheckedAndConsentCanBeDenied(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	_, cookie := k.member("ana", "Ana")
	if _, to := k.authorize(cookie, false); to.Query().Get("error") != "access_denied" || to.Query().Get("code") != "" {
		t.Fatal(to)
	}
	clientID, _ := k.authorize(cookie, true)
	bad := url.Values{"response_type": {"code"}, "client_id": {clientID}, "redirect_uri": {"https://evil.example/cb"},
		"code_challenge": {challenge()}, "code_challenge_method": {"S256"}}
	expect(t, k.send(req{method: "GET", path: "/api/oauth/authorize?" + bad.Encode(), cookie: cookie}), http.StatusBadRequest)
	bad.Set("redirect_uri", "https://a.example/cb")
	bad.Del("code_challenge")
	expect(t, k.send(req{method: "GET", path: "/api/oauth/authorize?" + bad.Encode(), cookie: cookie}), http.StatusBadRequest)
	expect(t, k.send(req{method: "POST", path: "/oauth/register", body: obj{"redirect_uris": []string{"http://evil.example/cb"}}}), http.StatusBadRequest)
}

func mcpCall(k kit, token string, body string) *httptest.ResponseRecorder {
	h := http.Header{"Accept": {"application/json, text/event-stream"}}
	if token != "" {
		h.Set("Authorization", "Bearer "+token)
	}
	hr := httptest.NewRequest("POST", "/mcp", strings.NewReader(body))
	hr.Header = h
	hr.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	k.h.ServeHTTP(w, hr)

	return w
}

func TestTheFullCodeFlowWithPKCEActsAsTheUserOnTheAPIAndMCP(t *testing.T) {
	k := newKit(t, "https://chatice.example")
	_, cookie := k.member("ana", "Ana")
	clientID, to := k.authorize(cookie, true)
	code := to.Query().Get("code")
	form := url.Values{"grant_type": {"authorization_code"}, "code": {code}, "client_id": {clientID},
		"redirect_uri": {"https://a.example/cb"}, "code_verifier": {"the-wrong-verifier-the-wrong-verifier-000000"}}
	if e := expect(t, k.token(form), http.StatusBadRequest); e["error"] != "invalid_grant" {
		t.Fatal(e)
	}
	clientID, to = k.authorize(cookie, true)
	form.Set("client_id", clientID)
	form.Set("code", to.Query().Get("code"))
	form.Set("code_verifier", verifier)
	w := k.token(form)
	tokens := expect(t, w, http.StatusOK)
	if tokens["token_type"] != "Bearer" || w.Header().Get("Cache-Control") != "no-store" {
		t.Fatal(tokens, w.Header())
	}
	access := tokens["access_token"].(string)
	expect(t, k.token(form), http.StatusBadRequest) // a code works once

	api := k.send(req{method: "POST", path: "/api/shopping_items", body: obj{"item": "coffee"}, header: http.Header{"Authorization": {"Bearer " + access}}})
	expect(t, api, http.StatusCreated)
	if w := k.send(req{method: "GET", path: "/api/shopping_items", header: http.Header{"Authorization": {"Bearer nope"}}}); w.Code != http.StatusUnauthorized || !strings.Contains(w.Header().Get("WWW-Authenticate"), "resource_metadata") {
		t.Fatal(w.Code, w.Header())
	}

	if w := mcpCall(k, "", `{"jsonrpc":"2.0","id":1,"method":"tools/list"}`); w.Code != http.StatusUnauthorized || !strings.Contains(w.Header().Get("WWW-Authenticate"), "/.well-known/oauth-protected-resource") {
		t.Fatal(w.Code, w.Header())
	}
	init := expect(t, mcpCall(k, access, `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}`), http.StatusOK)
	if init["result"].(obj)["instructions"] != service.Guide {
		t.Fatal("the guide is the server's instructions", init)
	}
	list := expect(t, mcpCall(k, access, `{"jsonrpc":"2.0","id":2,"method":"tools/list"}`), http.StatusOK)
	tools := list["result"].(obj)["tools"].([]any)
	if len(tools) != len(service.NewTools(nil).Specs()) {
		t.Fatal(len(tools))
	}
	called := expect(t, mcpCall(k, access, `{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"shopping_items_list","arguments":{}}}`), http.StatusOK)
	result := called["result"].(obj)
	if result["isError"] == true || result["structuredContent"].(obj)["total"] != 1.0 {
		t.Fatal(result)
	}
	failed := expect(t, mcpCall(k, access, `{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"expenses_create","arguments":{"amount":"x"}}}`), http.StatusOK)
	if failed["result"].(obj)["isError"] != true {
		t.Fatal("tool errors are tool results", failed)
	}

	refresh := url.Values{"grant_type": {"refresh_token"}, "refresh_token": {tokens["refresh_token"].(string)}, "client_id": {clientID}}
	expect(t, k.token(refresh), http.StatusOK)
	expect(t, k.token(refresh), http.StatusBadRequest) // rotated
	expect(t, k.token(url.Values{"grant_type": {"password"}}), http.StatusBadRequest)
}
