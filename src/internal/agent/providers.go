package agent

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"slices"
	"time"

	"chatice/src/internal/domain"
)

// Model is a chat model behind some AI service's API.
type Model interface {
	// Chat runs one non-streaming round. No tools means a plain text answer is expected.
	Chat(ctx context.Context, messages []Message, tools []Tool) (Message, error)
	// Name is the model's id at its service, for logs.
	Name() string
}

// Provider is an AI service the admin can pick: ready to use with a model and an API key.
type Provider struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	// Model is the one used when the admin leaves it blank.
	Model   string `json:"model"`
	connect func(model, key string) Model
}

// llmTimeout bounds one round; tool rounds with images can take a while.
const llmTimeout = 5 * time.Minute

// Providers are the AI services the admin can pick from. A new one is an entry here with its
// client (a Model).
var Providers = []Provider{
	{ID: "ollama", Name: "Ollama", Model: "deepseek-v4.1-flash:1017", connect: func(model, key string) Model {
		return Ollama{BaseURL: "https://ollama.com", APIKey: key, Model: model, HTTP: &http.Client{Timeout: llmTimeout}}
	}},
}

// ErrUnknownProvider: no provider has that id.
var ErrUnknownProvider = errors.New("unknown AI provider")

// Connect is the model of the AI the admin set.
func Connect(ai domain.AI) (Model, error) {
	i := slices.IndexFunc(Providers, func(p Provider) bool { return p.ID == ai.Provider })
	if i < 0 {
		return nil, fmt.Errorf("%w: %s", ErrUnknownProvider, ai.Provider)
	}
	p := Providers[i]
	if ai.Model == "" {
		ai.Model = p.Model
	}

	return p.connect(ai.Model, ai.APIKey), nil
}

// Check asks the model a short question, so a wrong key or model shows when it is set.
func Check(ctx context.Context, m Model) error {
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	if _, err := m.Chat(ctx, []Message{{Role: "user", Content: "Reply with OK."}}, nil); err != nil {
		return fmt.Errorf("the AI did not answer: %w", err)
	}

	return nil
}
