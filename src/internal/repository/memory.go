package repository

import (
	"context"
	"database/sql"
	"errors"

	"chatice/src/internal/domain"
)

// Memory is what the agent remembers: per-chat conversations and per-scope long-term memory
// and notes. Chats and scopes arrive as keyed hashes and texts sealed; it never sees them clear.
type Memory struct {
	db *sql.DB
}

func NewMemory(db *sql.DB) *Memory { return &Memory{db: db} }

// text is the single text column of the first row; "" when there is none.
func (m *Memory) text(ctx context.Context, query string, args ...any) (string, error) {
	var s string
	err := m.db.QueryRowContext(ctx, query, args...).Scan(&s)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}

	return s, err
}

// Append stores turns of a chat, all or none.
func (m *Memory) Append(ctx context.Context, chat string, turns ...domain.Said) error {
	tx, err := m.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	for _, t := range turns {
		if _, err := tx.ExecContext(ctx, "INSERT INTO conversation (chat, role, content) VALUES (?, ?, ?)", chat, t.Role, t.Content); err != nil {
			return err
		}
	}

	return tx.Commit()
}

func (m *Memory) History(ctx context.Context, chat string) ([]domain.Said, error) {
	rows, err := m.db.QueryContext(ctx, "SELECT role, content FROM conversation WHERE chat = ? ORDER BY id", chat)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var turns []domain.Said
	for rows.Next() {
		var t domain.Said
		if err := rows.Scan(&t.Role, &t.Content); err != nil {
			return nil, err
		}
		turns = append(turns, t)
	}

	return turns, rows.Err()
}

func (m *Memory) Summary(ctx context.Context, chat string) (string, error) {
	return m.text(ctx, "SELECT summary FROM conversation_summary WHERE chat = ?", chat)
}

// Compact replaces everything but the newest keep turns of a chat with summary.
func (m *Memory) Compact(ctx context.Context, chat string, keep int, summary string) error {
	tx, err := m.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.ExecContext(ctx, `DELETE FROM conversation WHERE chat = ?1 AND id NOT IN
		(SELECT id FROM conversation WHERE chat = ?1 ORDER BY id DESC LIMIT ?2)`, chat, keep); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO conversation_summary (chat, summary) VALUES (?, ?)
		ON CONFLICT (chat) DO UPDATE SET summary = excluded.summary`, chat, summary); err != nil {
		return err
	}

	return tx.Commit()
}

// Read is the scope's memory; "" when none was written.
func (m *Memory) Read(ctx context.Context, scope string) (string, error) {
	return m.text(ctx, "SELECT content FROM memories WHERE scope = ?", scope)
}

func (m *Memory) Write(ctx context.Context, scope, content string) error {
	_, err := m.db.ExecContext(ctx, `INSERT INTO memories (scope, content) VALUES (?, ?)
		ON CONFLICT (scope) DO UPDATE SET content = excluded.content`, scope, content)

	return err
}

// Note is a note's content; ErrNotFound when there is none.
func (m *Memory) Note(ctx context.Context, scope, slug string) (string, error) {
	var s string
	err := m.db.QueryRowContext(ctx, "SELECT content FROM notes WHERE scope = ? AND slug = ?", scope, slug).Scan(&s)
	if errors.Is(err, sql.ErrNoRows) {
		return "", domain.ErrNotFound
	}

	return s, err
}

func (m *Memory) SetNote(ctx context.Context, scope, slug, content string) error {
	_, err := m.db.ExecContext(ctx, `INSERT INTO notes (scope, slug, content) VALUES (?, ?, ?)
		ON CONFLICT (scope, slug) DO UPDATE SET content = excluded.content`, scope, slug, content)

	return err
}

func (m *Memory) DeleteNote(ctx context.Context, scope, slug string) error {
	_, err := m.db.ExecContext(ctx, "DELETE FROM notes WHERE scope = ? AND slug = ?", scope, slug)

	return err
}

// StoredNote is a note row; Content is sealed.
type StoredNote struct {
	Slug    string
	Content string
}

// Notes are the scope's notes, sorted by slug.
func (m *Memory) Notes(ctx context.Context, scope string) ([]StoredNote, error) {
	rows, err := m.db.QueryContext(ctx, "SELECT slug, content FROM notes WHERE scope = ? ORDER BY slug", scope)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var notes []StoredNote
	for rows.Next() {
		var n StoredNote
		if err := rows.Scan(&n.Slug, &n.Content); err != nil {
			return nil, err
		}
		notes = append(notes, n)
	}

	return notes, rows.Err()
}
