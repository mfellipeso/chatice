package telegram

import (
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"chatice/src/internal/agent"
	"chatice/src/internal/chat"
	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/i18n"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func init() {
	crypto.SetKey("test key")
	slog.SetDefault(slog.New(slog.NewTextHandler(io.Discard, nil)))
}

var ctx = context.Background()

type agentStub struct{ images [][]byte }

func (a *agentStub) Handle(_ context.Context, r agent.Request) (agent.Turn, error) {
	a.images = append(a.images, r.Image)

	return agent.Turn{Reply: "*R$ 5,00* <ok> & done"}, nil
}

// household is a bot whose chat API knows Ana (phone 5511987654321, not confirmed yet) and
// answers in the allowed group -100.
func household(t *testing.T) (*Bot, *service.Accounts, domain.User) {
	t.Helper()
	db, err := database.Open(ctx, ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	accounts := service.NewAccounts(repository.NewAccounts(db))
	ana, _ := accounts.CreateUser(ctx, domain.NewUser{Username: "ana", DisplayName: "Ana", Locale: "en"})
	accounts.SetPhone(ctx, ana.ID, domain.Telegram, "5511987654321")
	c := chat.New(&agentStub{}, accounts, []string{"-100"})

	return New("TOKEN", c, accounts, "en"), accounts, ana
}

// confirm does what the profile's Verify button and code field do.
func confirm(t *testing.T, accounts *service.Accounts, ana domain.User) {
	t.Helper()
	if to, err := accounts.LinkedChat(ctx, ana.ID, domain.Telegram); err != nil || to != "7" {
		t.Fatal(to, err)
	}
	code, err := accounts.IssueCode(ctx, ana.ID, domain.Telegram)
	if err != nil {
		t.Fatal(err)
	}
	if ok, _ := accounts.ConfirmCode(ctx, ana.ID, domain.Telegram, code); !ok {
		t.Fatal("not confirmed")
	}
}

func msg(t *testing.T, raw string) message {
	t.Helper()
	var m message
	if err := json.Unmarshal([]byte(raw), &m); err != nil {
		t.Fatal(err)
	}

	return m
}

func dm(t *testing.T, text string) message {
	return msg(t, `{"chat": {"id": 7, "type": "private"}, "from": {"id": 7, "is_bot": false}, "text": "`+text+`"}`)
}

func asJSON(v any) string { b, _ := json.Marshal(v); return string(b) }

func TestChatStyleBecomesEscapedHTML(t *testing.T) {
	if got := html("*R$ 5* <b> & x"); got != "<b>R$ 5</b> &lt;b&gt; &amp; x" {
		t.Error(got)
	}
	if got := html("2 * 3 = 6"); got != "2 * 3 = 6" {
		t.Error(got)
	}
}

func TestSendersShareTheirPhoneThenVerifyItOnTheWeb(t *testing.T) {
	b, accounts, ana := household(t)
	ask, ok := b.answer(ctx, dm(t, "hi"), nil)
	if !ok || ask.ChatID != int64(7) || !strings.Contains(asJSON(ask), `"request_contact":true`) {
		t.Fatal(asJSON(ask))
	}
	other := msg(t, `{"chat": {"id": 7, "type": "private"}, "from": {"id": 7}, "contact": {"phone_number": "5511987654321", "user_id": 99}}`)
	if _, ok := b.answer(ctx, other, nil); ok {
		t.Fatal("someone else's contact card links nothing")
	}
	own := msg(t, `{"chat": {"id": 7, "type": "private"}, "from": {"id": 7}, "contact": {"phone_number": "+551187654321", "user_id": 7}}`)
	shared, _ := b.answer(ctx, own, nil)
	if shared.Text != i18n.T("en", "telegram.shared") || !strings.Contains(asJSON(shared), `"remove_keyboard":true`) {
		t.Fatal("the code comes from the profile:", asJSON(shared))
	}
	if still, _ := b.answer(ctx, dm(t, "coffee 5"), nil); still.ReplyMarkup == nil {
		t.Fatal("unconfirmed phones do not count")
	}
	confirm(t, accounts, ana)
	if again, _ := b.answer(ctx, own, nil); !strings.Contains(again.Text, "Ana") {
		t.Fatal(again.Text)
	}
	reply, _ := b.answer(ctx, dm(t, "coffee 5"), nil)
	if reply.Text != "<b>R$ 5,00</b> &lt;ok&gt; &amp; done" || reply.ParseMode != "HTML" {
		t.Fatal(asJSON(reply))
	}
}

func TestTheLargestPhotoIsPicked(t *testing.T) {
	m := msg(t, `{"chat": {"id": 7, "type": "private"}, "from": {"id": 7}, "caption": "mercado",
		"photo": [{"file_id": "small", "width": 90}, {"file_id": "big", "width": 720}]}`)
	if m.photoID() != "big" || dm(t, "hi").photoID() != "" {
		t.Fatal(m.photoID())
	}
}

func TestPhotosAreAnsweredUnlessTheDownloadFailed(t *testing.T) {
	b, accounts, ana := household(t)
	accounts.ShareChat(ctx, domain.Telegram, "5511987654321", "7")
	confirm(t, accounts, ana)
	photo := msg(t, `{"chat": {"id": 7, "type": "private"}, "from": {"id": 7}, "photo": [{"file_id": "big"}]}`)
	if reply, ok := b.answer(ctx, photo, []byte("jpeg")); !ok || reply.ParseMode != "HTML" {
		t.Fatal(asJSON(reply))
	}
	if _, ok := b.answer(ctx, photo, nil); ok {
		t.Fatal("a photo that failed to download is dropped")
	}
}

func TestGroupsNeedAllowedChatsAndBotsAreIgnored(t *testing.T) {
	b, _, _ := household(t)
	group := func(id string) message {
		return msg(t, `{"chat": {"id": `+id+`, "type": "supergroup"}, "from": {"id": 8}, "text": "hi"}`)
	}
	if _, ok := b.answer(ctx, group("-200"), nil); ok {
		t.Fatal("a group not allowed is ignored")
	}
	if unknown, ok := b.answer(ctx, group("-100"), nil); !ok || unknown.ReplyMarkup != nil || unknown.Text != i18n.T("en", "telegram.unregistered_group") {
		t.Fatal("contact buttons work in private chats only", asJSON(unknown))
	}
	card := msg(t, `{"chat": {"id": -100, "type": "supergroup"}, "from": {"id": 8}, "contact": {"phone_number": "5511987654321", "user_id": 8}}`)
	if _, ok := b.answer(ctx, card, nil); ok {
		t.Fatal("codes never go to groups")
	}
	if _, ok := b.answer(ctx, msg(t, `{"chat": {"id": 7, "type": "private"}, "from": {"id": 9, "is_bot": true}, "text": "hi"}`), nil); ok {
		t.Fatal("bots are ignored")
	}
}

// api is a fake Bot API: one photo update, then nothing; it records what was sent.
type api struct {
	mu    sync.Mutex
	polls int
	sent  []string
}

func (a *api) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	a.mu.Lock()
	defer a.mu.Unlock()
	body, _ := io.ReadAll(r.Body)
	switch r.URL.Path {
	case "/botTOKEN/getUpdates":
		a.polls++
		result := "[]"
		if a.polls == 1 {
			result = `[{"update_id": 41, "message": {"chat": {"id": 7, "type": "private"}, "from": {"id": 7}, "photo": [{"file_id": "f1"}]}}]`
		} else if !strings.Contains(string(body), `"offset":42`) {
			result = `"bad offset"`
		}
		io.WriteString(w, `{"ok": true, "result": `+result+`}`)
	case "/botTOKEN/getMe":
		io.WriteString(w, `{"ok": true, "result": {"id": 1, "is_bot": true, "username": "chatice_bot"}}`)
	case "/botBAD/getMe":
		io.WriteString(w, `{"ok": false, "description": "Unauthorized"}`)
	case "/botTOKEN/getFile":
		io.WriteString(w, `{"ok": true, "result": {"file_path": "photos/f1.jpg"}}`)
	case "/file/botTOKEN/photos/f1.jpg":
		io.WriteString(w, "jpeg")
	case "/botTOKEN/sendMessage":
		a.sent = append(a.sent, string(body))
		io.WriteString(w, `{"ok": true, "result": {}}`)
	default:
		io.WriteString(w, `{"ok": false, "description": "Not Found"}`)
	}
}

func TestRunPollsDownloadsPhotosAndReplies(t *testing.T) {
	b, accounts, ana := household(t)
	accounts.ShareChat(ctx, domain.Telegram, "5511987654321", "7")
	confirm(t, accounts, ana)
	fake := &api{}
	srv := httptest.NewServer(fake)
	defer srv.Close()
	b.api = srv.URL
	run, stop := context.WithCancel(ctx)
	go b.Run(run)
	deadline := time.Now().Add(5 * time.Second)
	for {
		fake.mu.Lock()
		sent, polls := len(fake.sent), fake.polls
		fake.mu.Unlock()
		if sent > 0 && polls > 1 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("no reply sent")
		}
		time.Sleep(10 * time.Millisecond)
	}
	stop()
	if !strings.Contains(fake.sent[0], `"chat_id":7`) || !strings.Contains(fake.sent[0], `"parse_mode":"HTML"`) {
		t.Fatal(fake.sent)
	}
}

func TestSendGoesToTheAccountAndErrorsHideTheToken(t *testing.T) {
	b, _, _ := household(t)
	fake := &api{}
	srv := httptest.NewServer(fake)
	b.api = srv.URL
	if err := b.Send(ctx, "7", "code 123456"); err != nil || fake.sent[0] != `{"chat_id":"7","text":"code 123456"}` {
		t.Fatal(err, fake.sent)
	}
	if err := b.call(ctx, "nope", nil, nil); err == nil || err.Error() != "telegram error: Not Found" {
		t.Fatal(err)
	}
	srv.Close()
	if err := b.Send(ctx, "7", "x"); err == nil || strings.Contains(err.Error(), "TOKEN") {
		t.Fatal(err)
	}
}

func TestTheChannelChecksATokenAndSwapsTheBot(t *testing.T) {
	_, accounts, _ := household(t)
	c := chat.New(&agentStub{}, accounts, nil)
	fake := &api{}
	srv := httptest.NewServer(fake)
	defer srv.Close()
	run, stop := context.WithCancel(ctx)
	defer stop()
	ch := NewChannel(run, c, accounts, "en")
	ch.api = srv.URL
	if _, err := ch.Use(ctx, "BAD"); err == nil || c.On(domain.Telegram) {
		t.Fatal("a refused token runs no bot:", err)
	}
	if name, err := ch.Use(ctx, "TOKEN"); err != nil || name != "chatice_bot" || !c.On(domain.Telegram) {
		t.Fatal(name, err)
	}
	deadline := time.Now().Add(5 * time.Second)
	for {
		fake.mu.Lock()
		polls := fake.polls
		fake.mu.Unlock()
		if polls > 0 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("the bot is not polling")
		}
		time.Sleep(10 * time.Millisecond)
	}
	if _, err := ch.Use(ctx, ""); err != nil || c.On(domain.Telegram) {
		t.Fatal("a blank token stops the bot:", err)
	}
}
