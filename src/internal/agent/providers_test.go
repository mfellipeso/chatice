package agent

import (
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"

	"chatice/src/internal/domain"
)

func TestOllamaIsTheFirstProvider(t *testing.T) {
	if len(Providers) == 0 || Providers[0].ID != "ollama" || Providers[0].Model != "deepseek-v4.1-flash:1214" {
		t.Fatal(Providers)
	}
	m, err := Connect(domain.AI{Provider: "ollama", Model: "qwen", APIKey: "k"})
	if o, ok := m.(Ollama); err != nil || !ok || o.Model != "qwen" || o.APIKey != "k" || o.BaseURL != "https://ollama.com" {
		t.Fatal(m, err)
	}
	if m, _ := Connect(domain.AI{Provider: "ollama"}); m.Name() != Providers[0].Model {
		t.Fatal("a blank model is the provider's default:", m.Name())
	}
	if _, err := Connect(domain.AI{Provider: "nope", Model: "x"}); !errors.Is(err, ErrUnknownProvider) {
		t.Fatal(err)
	}
}

func TestCheckAsksTheModelAShortQuestion(t *testing.T) {
	url, f := serve(t, func(chatRequest) Message { return Message{Role: "assistant", Content: "OK"} })
	if err := Check(ctx, Ollama{BaseURL: url, Model: "m"}); err != nil {
		t.Fatal(err)
	}
	if r := f.reqs(); len(r) != 1 || len(r[0].Tools) != 0 || len(r[0].Messages) != 1 {
		t.Fatal(r)
	}
	denied := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		http.Error(w, "unauthorized", http.StatusUnauthorized)
	}))
	defer denied.Close()
	if err := Check(ctx, Ollama{BaseURL: denied.URL, Model: "m"}); err == nil {
		t.Fatal("a refused key fails the check")
	}
}

func TestWithoutAModelTurnsFailAndUseSwitchesIt(t *testing.T) {
	a := newAgent(t, "")
	a.Use(nil)
	if _, err := a.Handle(ctx, Request{Chat: "c", Sender: user("Ana", nil, "en"), Text: "hi"}); !errors.Is(err, ErrNoModel) {
		t.Fatal(err)
	}
	url, f := serve(t, func(chatRequest) Message { return Message{Role: "assistant", Content: "hello"} })
	a.Use(Ollama{BaseURL: url, Model: "m2"})
	turn, err := a.Handle(ctx, Request{Chat: "c", Sender: user("Ana", nil, "en"), Text: "hi"})
	if err != nil || turn.Reply != "hello" || len(f.reqs()) != 1 || f.reqs()[0].Model != "m2" {
		t.Fatal(turn, err)
	}
}
