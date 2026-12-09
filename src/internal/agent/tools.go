package agent

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"regexp"
	"slices"
	"strings"
	"unicode/utf8"

	"github.com/google/jsonschema-go/jsonschema"

	"chatice/src/internal/service"
)

// The agent's own tools: memory and notes, plus tool_search / tool_use, which reach the
// household registry. Registry tools are not sent on every round: the model searches them.

type scopeArg struct {
	Scope string `json:"scope,omitempty" jsonschema:"\"group\": shared with everyone in this group chat; \"user\": private to the sender. Default: group in a group chat, user in a private chat."`
}

type memoryWrite struct {
	Content string `json:"content" jsonschema:"The complete new memory (markdown). Replaces the previous content."`
	scopeArg
}

type noteRead struct {
	Slug string `json:"slug" jsonschema:"Note name: lowercase letters, digits and dashes (e.g. \"recurring-bills\")."`
	scopeArg
}

type noteWrite struct {
	Slug    string `json:"slug" jsonschema:"Note name: lowercase letters, digits and dashes (e.g. \"recurring-bills\")."`
	Content string `json:"content" jsonschema:"The complete note (markdown, first line a \"# Title\"). Replaces the note; empty deletes it."`
	scopeArg
}

type toolSearch struct {
	Query string `json:"query" jsonschema:"Regex terms separated by spaces, matched against tool names and descriptions."`
	Limit int    `json:"limit,omitempty" jsonschema:"How many matches to return (default 5, max 20)."`
}

type toolUse struct {
	Name      string         `json:"name" jsonschema:"Exact tool name, as tool_search returned it."`
	Arguments map[string]any `json:"arguments,omitempty" jsonschema:"The tool's arguments, following the schema tool_search returned."`
}

func def[T any](name, description string) Tool {
	s, err := jsonschema.For[T](nil)
	if err != nil {
		panic(err)
	}
	s.AdditionalProperties = nil
	if p := s.Properties["scope"]; p != nil {
		p.Enum = []any{"user", "group"}
	}

	return Tool{Type: "function", Function: Function{Name: name, Description: description, Parameters: s}}
}

// defs come in this order on purpose: maintenance only gets the first five (memory and notes).
var defs = []Tool{
	def[scopeArg]("memory_read", "Read a long-term memory (the group's or the sender's)."),
	def[memoryWrite]("memory_write", "Rewrite a long-term memory, the group's or the sender's: a short index linking that scope's notes as [[slug]] (full replacement, markdown, English)."),
	def[scopeArg]("note_list", "List the notes of a scope (slug and title)."),
	def[noteRead]("note_read", "Read one note."),
	def[noteWrite]("note_write", "Create or replace a note in a scope (full content, markdown, English). Empty content deletes it."),
	def[toolSearch]("tool_search", "Find the household tools for a task: query is one or more regex terms over tool names and descriptions (e.g. \"bill|boleto\", \"^pots_\"). Returns the best matches with their input schema."),
	def[toolUse]("tool_use", "Run a household tool found with tool_search: name plus its arguments object."),
}

var memoryDefs = defs[:5]

// scopes are what a turn's memory tools may touch: the sender's (user 0: none, while
// maintaining a group) and the group's ("" in a private chat).
type scopes struct {
	user  int64
	group string
}

// pick is the scope a tool call means: the chat's own one by default.
func (s scopes) pick(requested string) (string, error) {
	switch requested {
	case "", "group":
		if s.group != "" {
			return service.GroupScope(s.group), nil
		}
		if requested == "group" {
			return "", errors.New(`scope "group" only exists in a group chat: use "user"`)
		}
	case "user":
	default:
		return "", fmt.Errorf(`unknown scope %q: use "user" or "group"`, requested)
	}
	if s.user == 0 {
		return "", errors.New(`only the group's memory can change here: use scope "group"`)
	}

	return service.UserScope(s.user), nil
}

// own is the chat's own scope: the group's, or the sender's in a private chat.
func (s scopes) own() string {
	if s.group != "" {
		return service.GroupScope(s.group)
	}

	return service.UserScope(s.user)
}

// kind is "user" or "group", for logs: scopes carry chat ids.
func kind(scope string) string {
	k, _, _ := strings.Cut(scope, ":")

	return k
}

func args[T any](raw json.RawMessage) (T, error) {
	var v T
	if len(raw) == 0 {
		return v, nil
	}
	if err := json.Unmarshal(raw, &v); err != nil {
		return v, fmt.Errorf("invalid arguments: %w", err)
	}

	return v, nil
}

// runTool runs a tool call and returns what the model reads back: the result, or {"error"}.
func (a *Agent) runTool(ctx context.Context, name string, raw json.RawMessage, sc scopes) string {
	out, err := a.dispatch(ctx, name, raw, sc)
	if err != nil {
		out = map[string]string{"error": err.Error()}
	}
	text, err := json.Marshal(out)
	if err != nil {
		text, _ = json.Marshal(map[string]string{"error": err.Error()})
	}

	return string(text)
}

func (a *Agent) dispatch(ctx context.Context, name string, raw json.RawMessage, sc scopes) (any, error) {
	switch name {
	case "memory_read", "memory_write", "note_list", "note_read", "note_write":
		// noteWrite holds every field the memory and note tools take.
		in, err := args[noteWrite](raw)
		if err != nil {
			return nil, err
		}
		scope, err := sc.pick(in.Scope)
		if err != nil {
			return nil, err
		}

		return a.remember(ctx, name, scope, in)
	case "tool_search":
		in, err := args[toolSearch](raw)
		if err != nil {
			return nil, err
		}

		return a.search(in.Query, min(max(cmp.Or(in.Limit, 5), 1), 20)), nil
	case "tool_use":
		in, err := args[toolUse](raw)
		if err != nil {
			return nil, err
		}
		inner, _ := json.Marshal(in.Arguments)

		return a.tools.Call(ctx, in.Name, inner)
	default: // a registry tool called by name (known from the guide) runs directly
		return a.tools.Call(ctx, name, raw)
	}
}

func (a *Agent) remember(ctx context.Context, name, scope string, in noteWrite) (any, error) {
	chars := utf8.RuneCountInString(in.Content)
	switch name {
	case "memory_read":
		content, err := a.memory.Read(ctx, scope)

		return map[string]string{"content": content}, err
	case "memory_write":
		if err := a.memory.Write(ctx, scope, in.Content); err != nil {
			return nil, err
		}
		slog.InfoContext(ctx, "memory written", "scope", kind(scope), "chars", chars)
	case "note_list":
		return a.memory.Notes(ctx, scope)
	case "note_read":
		content, err := a.memory.Note(ctx, scope, in.Slug)

		return map[string]string{"slug": in.Slug, "content": content}, err
	case "note_write":
		if err := a.memory.WriteNote(ctx, scope, in.Slug, in.Content); err != nil {
			return nil, err
		}
		slog.InfoContext(ctx, "note written", "scope", kind(scope), "slug", in.Slug, "chars", chars)
	}

	return map[string]bool{"ok": true}, nil
}

type hit struct {
	Name        string             `json:"name"`
	Description string             `json:"description"`
	Score       int                `json:"score"`
	Parameters  *jsonschema.Schema `json:"parameters"`
}

// search ranks registry tools for a query: every whitespace-separated term is a
// case-insensitive regex (literal when it does not compile). Per term: the exact name scores
// 10, a name match 5, each description match 1 (at most 3). Hits carry their input schema.
func (a *Agent) search(query string, limit int) []hit {
	var terms []*regexp.Regexp
	for _, t := range strings.Fields(query) {
		re, err := regexp.Compile("(?i)" + t)
		if err != nil {
			re = regexp.MustCompile("(?i)" + regexp.QuoteMeta(t))
		}
		terms = append(terms, re)
	}
	hits := []hit{}
	for _, s := range a.tools.Specs() {
		score := 0
		for i, t := range terms {
			switch {
			case strings.EqualFold(strings.Fields(query)[i], s.Name):
				score += 10
			case t.MatchString(s.Name):
				score += 5
			}
			score += len(t.FindAllStringIndex(s.Description, 3))
		}
		if score > 0 {
			hits = append(hits, hit{s.Name, s.Description, score, s.Schema})
		}
	}
	slices.SortFunc(hits, func(x, y hit) int { return cmp.Or(cmp.Compare(y.Score, x.Score), strings.Compare(x.Name, y.Name)) })

	return hits[:min(limit, len(hits))]
}
