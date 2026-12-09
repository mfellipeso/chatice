// Package agent is the household assistant: it assembles the prompt, runs the tool-calling
// loop against the LLM, remembers each chat and compacts it as it grows.
package agent

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"chatice/src/internal/crypto"
	"chatice/src/internal/domain"
	"chatice/src/internal/service"
)

// fallback is sent when the model never answers with text.
const fallback = "Sorry, I could not finish that. Could you rephrase?"

type Agent struct {
	tools  *service.Tools
	memory *service.Memory
	// model is swapped when the admin sets another AI.
	model   Model
	modelMu sync.RWMutex
	// MaxSteps are the tool-calling rounds per message.
	MaxSteps int
	// MaxHistory are the stored turns per chat that trigger compaction.
	MaxHistory int
	// Keep are the turns kept verbatim after compaction.
	Keep int
	// ponytail: global lock keeps per-chat history consistent; per-chat locks if chats must run in parallel.
	mu sync.Mutex
}

// New is the agent talking to m; nil until an AI is set (turns fail with ErrNoModel).
func New(tools *service.Tools, memory *service.Memory, m Model) *Agent {
	return &Agent{tools: tools, memory: memory, model: m, MaxSteps: 6, MaxHistory: 40, Keep: 10}
}

// ErrNoModel: the admin has not set an AI yet.
var ErrNoModel = errors.New("no AI is set: the admin sets one in /admin")

// Use makes the agent talk to m from the next round on.
func (a *Agent) Use(m Model) {
	a.modelMu.Lock()
	defer a.modelMu.Unlock()
	a.model = m
}

func (a *Agent) current() Model {
	a.modelMu.RLock()
	defer a.modelMu.RUnlock()

	return a.model
}

// Request is one message to answer. Chat is the conversation's id on its channel.
type Request struct {
	Chat   string
	Group  bool
	Sender domain.User
	Text   string
	// Image is a photo the model sees (e.g. a store receipt); never stored.
	Image []byte
}

// Call is a tool the agent ran; tool_use is recorded as the registry tool it ran.
type Call struct {
	Name string
	Args json.RawMessage
}

// Turn is what the agent did for one message: the reply and every tool call, in order.
type Turn struct {
	Reply string
	Calls []Call
}

// chatTag identifies a chat in logs without its id.
func chatTag(chat string) string { return crypto.MAC(chat)[:12] }

// Handle answers one message in the sender's language. Logs carry sizes, never texts.
func (a *Agent) Handle(ctx context.Context, r Request) (Turn, error) {
	tag := chatTag(r.Chat)
	slog.InfoContext(ctx, "message received", "chat", tag, "group", r.Group, "user", r.Sender.ID,
		"chars", utf8.RuneCountInString(r.Text), "photo", r.Image != nil)
	t, err := a.turn(ctx, r)
	if err != nil {
		slog.ErrorContext(ctx, "turn failed", "chat", tag, "error", err.Error())

		return t, err
	}
	slog.InfoContext(ctx, "reply sent", "chat", tag, "chars", utf8.RuneCountInString(t.Reply), "tool_calls", len(t.Calls))

	return t, nil
}

func (a *Agent) turn(ctx context.Context, r Request) (Turn, error) {
	if r.Image != nil {
		r.Text = strings.TrimSpace(strings.TrimSpace(r.Text) + " [photo]")
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	sc := scopes{user: r.Sender.ID}
	if r.Group {
		sc.group = r.Chat
	}
	summary, err := a.memory.Summary(ctx, r.Chat)
	if err != nil {
		return Turn{}, err
	}
	history, err := a.memory.History(ctx, r.Chat)
	if err != nil {
		return Turn{}, err
	}
	memory, err := a.memory.Read(ctx, sc.own())
	if err != nil {
		return Turn{}, err
	}
	var private string
	if r.Group {
		if private, err = a.memory.Read(ctx, service.UserScope(r.Sender.ID)); err != nil {
			return Turn{}, err
		}
	}

	// Cache-friendly order: static, then slowly changing, then history, then per turn.
	messages := []Message{{Role: "system", Content: system}, {Role: "system", Content: state(memory, summary)}}
	for _, h := range history {
		messages = append(messages, Message{Role: h.Role, Content: h.Content})
	}
	now := time.Now().Format("2006-01-02 15:04 (Monday)")
	messages = append(messages, Message{Role: "user", Content: userTurn(now, r, private), Images: imageList(r.Image)})

	t, err := a.loop(ctx, &messages, defs, sc)
	if err != nil {
		return t, err
	}
	if t.Reply == "" {
		final, err := a.chat(ctx, messages, nil)
		if err != nil {
			return t, err
		}
		t.Reply = final.Content
	}
	if strings.TrimSpace(t.Reply) == "" {
		t.Reply = fallback
	}

	// Only the user's text and the final answer are remembered; tool traffic is dropped.
	stored := append(history, domain.Said{Role: "user", Content: said(r.Sender.DisplayName, r.Text)}, domain.Said{Role: "assistant", Content: t.Reply})
	if err := a.memory.Append(ctx, r.Chat, stored[len(history):]...); err != nil {
		return t, err
	}
	if len(stored) > a.MaxHistory {
		// In a group, what is folded away belongs to the group, not to the last sender.
		if r.Group {
			sc.user = 0
		}
		if err := a.compact(ctx, r.Chat, sc, summary, stored); err != nil {
			return t, err
		}
	}

	return t, nil
}

func imageList(image []byte) [][]byte {
	if image == nil {
		return nil
	}

	return [][]byte{image}
}

// loop calls the model until it answers with text or MaxSteps tool rounds pass.
func (a *Agent) loop(ctx context.Context, messages *[]Message, tools []Tool, sc scopes) (Turn, error) {
	var t Turn
	for range a.MaxSteps {
		reply, err := a.chat(ctx, *messages, tools)
		if err != nil {
			return t, err
		}
		if len(reply.ToolCalls) == 0 {
			t.Reply = reply.Content

			return t, nil
		}
		*messages = append(*messages, reply)
		for _, c := range reply.ToolCalls {
			name, raw := c.Function.Name, c.Function.Arguments
			call := Call{name, raw}
			if name == "tool_use" {
				var use struct {
					Name      string          `json:"name"`
					Arguments json.RawMessage `json:"arguments"`
				}
				if json.Unmarshal(raw, &use) == nil && use.Name != "" {
					call = Call{use.Name, use.Arguments}
				}
			}
			t.Calls = append(t.Calls, call)
			*messages = append(*messages, Message{Role: "tool", Content: a.runTool(ctx, name, raw, sc), ToolName: name})
		}
	}

	return t, nil
}

// maintain runs before turns leave the context: it saves what must last into notes and
// refactors the memory into a short index. Failures are logged; the conversation goes on.
func (a *Agent) maintain(ctx context.Context, transcript string, sc scopes) {
	scope := sc.own()
	notes, _ := a.memory.Notes(ctx, scope)
	index := make([]string, len(notes))
	for i, n := range notes {
		index[i] = "- [[" + n.Slug + "]] " + n.Title
	}
	memory, _ := a.memory.Read(ctx, scope)
	input := "Current memory:\n" + orEmpty(memory, "(empty)") + "\n\nNotes:\n" + orEmpty(strings.Join(index, "\n"), "(none)") +
		"\n\nConversation leaving the context:\n" + transcript
	messages := []Message{{Role: "system", Content: maintainPrompt}, {Role: "user", Content: input}}
	t, err := a.loop(ctx, &messages, memoryDefs, sc)
	if err != nil {
		slog.WarnContext(ctx, "memory maintenance failed", "error", err.Error())

		return
	}
	slog.InfoContext(ctx, "memory maintained", "tool_calls", len(t.Calls))
}

// compact folds the oldest turns into the rolling summary, keeping the newest Keep verbatim.
func (a *Agent) compact(ctx context.Context, chat string, sc scopes, previous string, stored []domain.Said) error {
	old := stored[:max(len(stored)-a.Keep, 0)]
	lines := make([]string, len(old))
	for i, s := range old {
		lines[i] = s.Role + ": " + s.Content
	}
	transcript := strings.Join(lines, "\n")
	a.maintain(ctx, transcript, sc)
	input := "Previous summary:\n" + orEmpty(previous, "(none)") + "\n\nConversation:\n" + transcript
	summary, err := a.chat(ctx, []Message{{Role: "system", Content: compactPrompt}, {Role: "user", Content: input}}, nil)
	if err != nil {
		return err
	}
	if err := a.memory.Compact(ctx, chat, a.Keep, summary.Content); err != nil {
		return err
	}
	slog.InfoContext(ctx, "history compacted", "chat", chatTag(chat), "compacted", len(old))

	return nil
}

// chat is one timed LLM round.
func (a *Agent) chat(ctx context.Context, messages []Message, tools []Tool) (Message, error) {
	m := a.current()
	if m == nil {
		return Message{}, ErrNoModel
	}
	start := time.Now()
	reply, err := m.Chat(ctx, messages, tools)
	ms := time.Since(start).Milliseconds()
	if err != nil {
		slog.WarnContext(ctx, "llm round failed", "model", m.Name(), "ms", ms, "error", err.Error())

		return reply, err
	}
	slog.InfoContext(ctx, "llm round", "model", m.Name(), "ms", ms, "messages", len(messages), "tool_calls", len(reply.ToolCalls))

	return reply, nil
}
