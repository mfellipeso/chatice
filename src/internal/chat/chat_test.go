package chat_test

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"strings"
	"testing"

	"chatice/src/internal/agent"
	"chatice/src/internal/chat"
	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func init() {
	crypto.SetKey("test key")
	slog.SetDefault(slog.New(slog.NewTextHandler(io.Discard, nil)))
}

var ctx = context.Background()

// agentStub answers "done" and remembers what it was asked.
type agentStub struct{ asked []agent.Request }

func (a *agentStub) Handle(_ context.Context, r agent.Request) (agent.Turn, error) {
	a.asked = append(a.asked, r)

	return agent.Turn{Reply: "done"}, nil
}

// outbox records what a channel was asked to send.
type outbox struct{ to, text string }

func (o *outbox) Send(_ context.Context, to, text string) error {
	o.to, o.text = to, text

	return nil
}

// household is the chat API with Ana (phone 5511987654321) and an allowed group "g1".
func household(t *testing.T) (*chat.Service, *service.Accounts, *agentStub, domain.User) {
	t.Helper()
	db, err := database.Open(ctx, ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	accounts := service.NewAccounts(repository.NewAccounts(db))
	ana, err := accounts.CreateUser(ctx, domain.NewUser{Username: "ana", DisplayName: "Ana", Locale: "en"})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := accounts.SetPhone(ctx, ana.ID, domain.Telegram, "5511987654321"); err != nil {
		t.Fatal(err)
	}
	stub := &agentStub{}

	return chat.New(stub, accounts, []string{"g1"}), accounts, stub, ana
}

// verify links the account "7" to Ana: it shares her phone, the web sends a code, she types it.
func verify(t *testing.T, s *chat.Service, accounts *service.Accounts, ana domain.User) {
	t.Helper()
	out := &outbox{}
	s.Register(domain.Telegram, out)
	if _, err := accounts.ShareChat(ctx, domain.Telegram, "+551187654321", "7"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal("nobody is linked yet", err)
	}
	if err := s.SendCode(ctx, ana, domain.Telegram); err != nil {
		t.Fatal(err)
	}
	code := strings.Map(func(r rune) rune {
		if r >= '0' && r <= '9' {
			return r
		}

		return -1
	}, out.text)
	if out.to != "7" || !strings.Contains(out.text, "@ana") {
		t.Fatal(out)
	}
	if ok, err := accounts.ConfirmCode(ctx, ana.ID, domain.Telegram, code); !ok || err != nil {
		t.Fatal("not confirmed", err)
	}
}

func TestRegisteredSendersAreHandledInPrivateAndAllowedGroups(t *testing.T) {
	s, accounts, stub, ana := household(t)
	dm := chat.Message{Chat: "7", From: "7", Text: "  coffee 5 "}
	if reply, ok := s.Respond(ctx, domain.Telegram, dm); !ok || !reply.Unregistered {
		t.Fatal("unknown senders get the fixed reply", reply, ok)
	}
	verify(t, s, accounts, ana)
	if reply, ok := s.Respond(ctx, domain.Telegram, dm); !ok || reply.Text != "done" {
		t.Fatal(reply, ok)
	}
	group := chat.Message{Chat: "g1", From: "7", Group: true, Text: "coffee"}
	if reply, ok := s.Respond(ctx, domain.Telegram, group); !ok || reply.Text != "done" {
		t.Fatal(reply, ok)
	}
	if r := stub.asked[0]; r.Chat != "7" || r.Group || r.Sender.ID != ana.ID || r.Text != "coffee 5" {
		t.Fatalf("%+v", r)
	}
	if r := stub.asked[1]; r.Chat != "g1" || !r.Group {
		t.Fatalf("%+v", r)
	}
	if reply, ok := s.Respond(ctx, domain.Telegram, chat.Message{Chat: "8", From: "8", Text: "hi"}); !ok || !reply.Unregistered {
		t.Fatal("another account is still unknown", reply)
	}
}

func TestAPhotoWithoutTextIsHandled(t *testing.T) {
	s, accounts, stub, ana := household(t)
	verify(t, s, accounts, ana)
	if _, ok := s.Respond(ctx, domain.Telegram, chat.Message{Chat: "7", From: "7", Image: []byte("jpeg")}); !ok {
		t.Fatal("not handled")
	}
	if r := stub.asked[0]; r.Text != "" || string(r.Image) != "jpeg" {
		t.Fatalf("%+v", r)
	}
}

func TestBotsEmptyMessagesAndForeignGroupsAreIgnored(t *testing.T) {
	s, accounts, stub, ana := household(t)
	verify(t, s, accounts, ana)
	for _, m := range []chat.Message{
		{Chat: "7", From: "7", Text: "hi", FromBot: true},
		{Chat: "7", From: "7", Text: "  "},
		{Chat: "g2", From: "7", Group: true, Text: "hi"},
		{Chat: "g2", From: "9", Group: true, Text: "hi"},
	} {
		if reply, ok := s.Respond(ctx, domain.Telegram, m); ok {
			t.Errorf("%+v answered %+v", m, reply)
		}
	}
	if len(stub.asked) != 0 {
		t.Fatal(stub.asked)
	}
}

func TestCodesNeedARunningChannelAndASharedPhone(t *testing.T) {
	s, accounts, _, ana := household(t)
	if err := s.SendCode(ctx, ana, domain.Telegram); !errors.Is(err, chat.ErrChannelOff) || s.On(domain.Telegram) {
		t.Fatal(err)
	}
	out := &outbox{}
	s.Register(domain.Telegram, out)
	if err := s.SendCode(ctx, ana, domain.Telegram); !errors.Is(err, domain.ErrNotFound) || out.text != "" {
		t.Fatal("the phone was not shared with the bot yet", err)
	}
	accounts.ShareChat(ctx, domain.Telegram, "5511987654321", "7")
	if err := s.SendCode(ctx, ana, domain.Telegram); err != nil {
		t.Fatal(err)
	}
	if err := s.SendCode(ctx, ana, domain.Telegram); !errors.Is(err, service.ErrCodeNotIssued) {
		t.Fatal("one code a minute", err)
	}
}

type noAI struct{}

func (noAI) Handle(context.Context, agent.Request) (agent.Turn, error) {
	return agent.Turn{}, agent.ErrNoModel
}

func TestWithoutAnAIMembersGetAFixedReply(t *testing.T) {
	s, accounts, _, ana := household(t)
	verify(t, s, accounts, ana)
	s = chat.New(noAI{}, accounts, nil)
	reply, ok := s.Respond(ctx, domain.Telegram, chat.Message{Chat: "7", From: "7", Text: "hi"})
	if !ok || reply.Text == "" || reply.Unregistered {
		t.Fatal(reply, ok)
	}
}

func TestAChannelCanBeRegisteredAndRemoved(t *testing.T) {
	s, _, _, ana := household(t)
	s.Register(domain.Telegram, &outbox{})
	if !s.On(domain.Telegram) {
		t.Fatal("on")
	}
	s.Register(domain.Telegram, nil)
	if s.On(domain.Telegram) {
		t.Fatal("a nil sender turns the channel off")
	}
	if err := s.SendCode(ctx, ana, domain.Telegram); !errors.Is(err, chat.ErrChannelOff) {
		t.Fatal(err)
	}
}
