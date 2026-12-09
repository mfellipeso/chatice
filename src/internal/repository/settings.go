package repository

import (
	"context"
	"database/sql"
	"errors"

	"chatice/src/internal/domain"
)

// Settings are what the admin configures in the app, by name.
type Settings struct {
	db *sql.DB
}

func NewSettings(db *sql.DB) *Settings { return &Settings{db: db} }

// Get is the stored value; ErrNotFound when unset.
func (s *Settings) Get(ctx context.Context, name string) (string, error) {
	var v string
	err := s.db.QueryRowContext(ctx, "SELECT value FROM settings WHERE name = ?", name).Scan(&v)
	if errors.Is(err, sql.ErrNoRows) {
		return "", domain.ErrNotFound
	}

	return v, err
}

func (s *Settings) Put(ctx context.Context, name, value string) error {
	_, err := s.db.ExecContext(ctx, "INSERT INTO settings (name, value) VALUES (?, ?) ON CONFLICT (name) DO UPDATE SET value = excluded.value", name, value)

	return err
}

func (s *Settings) Delete(ctx context.Context, name string) error {
	_, err := s.db.ExecContext(ctx, "DELETE FROM settings WHERE name = ?", name)

	return err
}
