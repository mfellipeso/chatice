package service

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"unicode/utf8"

	"chatice/src/internal/crypto"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
)

const (
	// MemoryMax keeps a memory small enough to always fit in the prompt.
	MemoryMax = 2000
	NoteMax   = 8000
)

// UserScope is a person's private memory and notes.
func UserScope(id int64) string { return fmt.Sprintf("user:%d", id) }

// GroupScope is the memory and notes shared by everyone in a group chat.
func GroupScope(chat string) string { return "group:" + chat }

// Memory is what the agent remembers: each chat's recent turns and rolling summary, and per
// scope a long-term memory (a short index, always in the prompt) linking notes as [[slug]].
// Chats and scopes carry chat ids, so they are stored as keyed hashes; texts are sealed.
type Memory struct {
	repo *repository.Memory
}

func NewMemory(repo *repository.Memory) *Memory { return &Memory{repo: repo} }

func unsealed(s string, err error) (string, error) {
	if err != nil || s == "" {
		return s, err
	}

	return crypto.Unseal(s)
}

func (m *Memory) Append(ctx context.Context, chat string, turns ...domain.Said) error {
	sealed := make([]domain.Said, len(turns))
	for i, t := range turns {
		sealed[i] = domain.Said{Role: t.Role, Content: crypto.Seal(t.Content)}
	}

	return m.repo.Append(ctx, crypto.MAC(chat), sealed...)
}

func (m *Memory) History(ctx context.Context, chat string) ([]domain.Said, error) {
	turns, err := m.repo.History(ctx, crypto.MAC(chat))
	for i := range turns {
		if err != nil {
			break
		}
		turns[i].Content, err = crypto.Unseal(turns[i].Content)
	}

	return turns, err
}

// Summary is the chat's rolling summary of older turns; "" when none.
func (m *Memory) Summary(ctx context.Context, chat string) (string, error) {
	return unsealed(m.repo.Summary(ctx, crypto.MAC(chat)))
}

// Compact replaces everything but the newest keep turns of the chat with summary.
func (m *Memory) Compact(ctx context.Context, chat string, keep int, summary string) error {
	return m.repo.Compact(ctx, crypto.MAC(chat), keep, crypto.Seal(summary))
}

// Read is the scope's memory; "" when none was written.
func (m *Memory) Read(ctx context.Context, scope string) (string, error) {
	return unsealed(m.repo.Read(ctx, crypto.MAC(scope)))
}

// Write replaces the scope's memory. Every [[slug]] it links must be a note of the same scope.
func (m *Memory) Write(ctx context.Context, scope, content string) error {
	if utf8.RuneCountInString(content) > MemoryMax {
		return fmt.Errorf("memory too long (max %d chars): condense it, keep only what still matters", MemoryMax)
	}
	var missing []string
	for _, part := range strings.Split(content, "[[")[1:] {
		slug, _, linked := strings.Cut(part, "]]")
		if !linked {
			continue
		}
		if _, err := m.Note(ctx, scope, slug); err != nil {
			missing = append(missing, slug)
		}
	}
	if missing != nil {
		return fmt.Errorf("memory links to missing notes %q: create them with note_write first", missing)
	}

	return m.repo.Write(ctx, crypto.MAC(scope), crypto.Seal(content))
}

func validSlug(slug string) error {
	valid := slug != "" && len(slug) <= 64 && slug[0] != '-' &&
		strings.Trim(slug, "abcdefghijklmnopqrstuvwxyz0123456789-") == ""
	if !valid {
		return fmt.Errorf("invalid note slug %q: use lowercase letters, digits and dashes", slug)
	}

	return nil
}

func (m *Memory) Note(ctx context.Context, scope, slug string) (string, error) {
	if err := validSlug(slug); err != nil {
		return "", err
	}
	content, err := m.repo.Note(ctx, crypto.MAC(scope), slug)
	if errors.Is(err, domain.ErrNotFound) {
		return "", fmt.Errorf("no note named %q; use note_list to see the notes", slug)
	}

	return unsealed(content, err)
}

// WriteNote replaces a note; blank content deletes it.
func (m *Memory) WriteNote(ctx context.Context, scope, slug, content string) error {
	if err := validSlug(slug); err != nil {
		return err
	}
	if strings.TrimSpace(content) == "" {
		return m.repo.DeleteNote(ctx, crypto.MAC(scope), slug)
	}
	if utf8.RuneCountInString(content) > NoteMax {
		return fmt.Errorf("note too long (max %d chars): split it into smaller topics", NoteMax)
	}

	return m.repo.SetNote(ctx, crypto.MAC(scope), slug, crypto.Seal(content))
}

// Notes lists the scope's notes by slug, each with its title (first line).
func (m *Memory) Notes(ctx context.Context, scope string) ([]domain.Note, error) {
	stored, err := m.repo.Notes(ctx, crypto.MAC(scope))
	if err != nil {
		return nil, err
	}
	notes := []domain.Note{}
	for _, n := range stored {
		content, err := crypto.Unseal(n.Content)
		if err != nil {
			return nil, err
		}
		title, _, _ := strings.Cut(content, "\n")
		notes = append(notes, domain.Note{Slug: n.Slug, Title: title})
	}

	return notes, nil
}
