package service_test

import (
	"context"
	"database/sql"
	"errors"
	"strings"
	"testing"

	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func newSettings(t *testing.T) (*service.Settings, *sql.DB) {
	t.Helper()
	db, err := database.Open(context.Background(), ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })

	return service.NewSettings(repository.NewSettings(db)), db
}

func TestTheAIAndTheBotTokenAreStoredSealed(t *testing.T) {
	s, db := newSettings(t)
	ctx := context.Background()
	if ais, err := s.AIs(ctx); err != nil || len(ais.List) != 0 {
		t.Fatal("no AI until the admin adds one:", ais, err)
	}
	if bot, err := s.Telegram(ctx); err != nil || bot != (domain.TelegramBot{}) {
		t.Fatal(bot, err)
	}
	ai, err := s.AddAI(ctx, domain.AI{Provider: "ollama", Model: "m1", APIKey: "sk-secret"})
	if err != nil {
		t.Fatal(err)
	}
	bot := domain.TelegramBot{Token: "123:bot-secret", Username: "chatice_bot", Off: true}
	if err := s.SetTelegram(ctx, bot); err != nil {
		t.Fatal(err)
	}
	if got, _ := s.AIs(ctx); len(got.List) != 1 || got.List[0] != ai {
		t.Fatal(got)
	}
	if got, _ := s.Telegram(ctx); got != bot {
		t.Fatal(got)
	}
	rows, _ := db.Query("SELECT value FROM settings")
	defer rows.Close()
	for rows.Next() {
		var v string
		rows.Scan(&v)
		if strings.Contains(v, "secret") || strings.Contains(v, "ollama") {
			t.Fatal("stored in clear:", v)
		}
	}
}

func TestAIsAreAListWithOneActive(t *testing.T) {
	s, _ := newSettings(t)
	ctx := context.Background()
	first, _ := s.AddAI(ctx, domain.AI{Provider: "ollama", Model: "a", APIKey: "k1"})
	second, _ := s.AddAI(ctx, domain.AI{Provider: "ollama", Model: "b", APIKey: "k2"})
	ais, _ := s.AIs(ctx)
	if cur, ok := ais.Current(); !ok || cur.ID != first.ID || first.ID == second.ID {
		t.Fatal("the first one added is the active one:", ais)
	}
	if err := s.ActivateAI(ctx, second.ID); err != nil {
		t.Fatal(err)
	}
	if ais, _ = s.AIs(ctx); ais.Active != second.ID {
		t.Fatal(ais)
	}
	if err := s.ActivateAI(ctx, 99); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal(err)
	}
	if err := s.RemoveAI(ctx, second.ID); !errors.Is(err, service.ErrActiveAI) {
		t.Fatal("the active one stays:", err)
	}
	if err := s.RemoveAI(ctx, first.ID); err != nil {
		t.Fatal(err)
	}
	if ais, _ = s.AIs(ctx); len(ais.List) != 1 || ais.List[0].ID != second.ID {
		t.Fatal(ais)
	}
	third, _ := s.AddAI(ctx, domain.AI{Provider: "ollama", Model: "c"})
	if third.ID <= second.ID {
		t.Fatal("ids are not reused:", third)
	}
}

func TestSecretsShowOnlyTheirLastDigits(t *testing.T) {
	if got := service.Hint("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"); got != "Dsaw" {
		t.Fatal(got)
	}
	for _, short := range []string{"", "abc", "short-key"} {
		if got := service.Hint(short); got != "" {
			t.Fatal("a short secret shows nothing:", short, got)
		}
	}
}
