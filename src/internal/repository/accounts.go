package repository

import (
	"cmp"
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/ncruces/go-sqlite3"

	"chatice/src/internal/domain"
)

// Accounts is users, their browser sessions and their chat contacts.
type Accounts struct {
	db *sql.DB
}

func NewAccounts(db *sql.DB) *Accounts { return &Accounts{db: db} }

const userColumns = "users.id, users.username, users.display_name, users.locale, users.pronouns, users.admin"

func scanUser(row interface{ Scan(...any) error }, extra ...any) (domain.User, error) {
	var u domain.User
	err := row.Scan(append([]any{&u.ID, &u.Username, &u.DisplayName, &u.Locale, &u.Pronouns, &u.Admin}, extra...)...)
	if errors.Is(err, sql.ErrNoRows) {
		err = domain.ErrNotFound
	}

	return u, err
}

func (a *Accounts) CreateUser(ctx context.Context, u domain.NewUser) (domain.User, error) {
	result, err := a.db.ExecContext(ctx, "INSERT INTO users (username, display_name, locale, pronouns) VALUES (?, ?, ?, NULLIF(?, ''))", u.Username, u.DisplayName, u.Locale, u.Pronouns)
	if errors.Is(err, sqlite3.CONSTRAINT_UNIQUE) {
		return domain.User{}, domain.ErrTaken
	}
	if err != nil {
		return domain.User{}, err
	}
	id, err := result.LastInsertId()
	if err != nil {
		return domain.User{}, err
	}

	return a.User(ctx, id)
}

// CreateFirstAdmin makes u the admin, with its password hash, unless an admin exists already
// (then ErrNotFound): one statement, so two racing setups cannot both win.
func (a *Accounts) CreateFirstAdmin(ctx context.Context, u domain.NewUser, hash string) (domain.User, error) {
	result, err := a.db.ExecContext(ctx, `INSERT INTO users (username, display_name, locale, pronouns, password_hash, admin)
		SELECT ?, ?, ?, NULLIF(?, ''), ?, 1 WHERE NOT EXISTS (SELECT 1 FROM users WHERE admin)`, u.Username, u.DisplayName, u.Locale, u.Pronouns, hash)
	if errors.Is(err, sqlite3.CONSTRAINT_UNIQUE) {
		return domain.User{}, domain.ErrTaken
	}
	if err != nil {
		return domain.User{}, err
	}
	if n, err := result.RowsAffected(); err != nil || n == 0 {
		return domain.User{}, cmp.Or(err, domain.ErrNotFound)
	}
	id, err := result.LastInsertId()
	if err != nil {
		return domain.User{}, err
	}

	return a.User(ctx, id)
}

// HasAdmin reports whether some user is an admin.
func (a *Accounts) HasAdmin(ctx context.Context) (bool, error) {
	var ok bool
	err := a.db.QueryRowContext(ctx, "SELECT EXISTS (SELECT 1 FROM users WHERE admin)").Scan(&ok)

	return ok, err
}

func (a *Accounts) User(ctx context.Context, id int64) (domain.User, error) {
	return scanUser(a.db.QueryRowContext(ctx, "SELECT "+userColumns+" FROM users WHERE id = ?", id))
}

func (a *Accounts) Users(ctx context.Context) ([]domain.User, error) {
	rows, err := a.db.QueryContext(ctx, "SELECT "+userColumns+" FROM users ORDER BY display_name")
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	users := []domain.User{}
	for rows.Next() {
		u, err := scanUser(rows)
		if err != nil {
			return nil, err
		}
		users = append(users, u)
	}

	return users, rows.Err()
}

// Credentials is the user and their password hash; ErrNotFound when either is missing.
func (a *Accounts) Credentials(ctx context.Context, username string) (domain.User, string, error) {
	var hash string
	u, err := scanUser(a.db.QueryRowContext(ctx, "SELECT "+userColumns+", password_hash FROM users WHERE username = ? AND password_hash IS NOT NULL", username), &hash)

	return u, hash, err
}

func (a *Accounts) exec(ctx context.Context, query string, args ...any) error {
	result, err := a.db.ExecContext(ctx, query, args...)
	if err != nil {
		return err
	}
	n, err := result.RowsAffected()
	if err == nil && n == 0 {
		err = domain.ErrNotFound
	}

	return err
}

func (a *Accounts) SetPassword(ctx context.Context, id int64, hash string) error {
	return a.exec(ctx, "UPDATE users SET password_hash = ? WHERE id = ?", hash, id)
}

func (a *Accounts) SetPronouns(ctx context.Context, id int64, code *string) error {
	return a.exec(ctx, "UPDATE users SET pronouns = ? WHERE id = ?", code, id)
}

func (a *Accounts) UpdateProfile(ctx context.Context, id int64, name, locale string) error {
	return a.exec(ctx, "UPDATE users SET display_name = ?, locale = ? WHERE id = ?", name, locale, id)
}

// DeleteUser removes the user and everything private to them: their private conversations
// (keyed like their chat accounts), the memory and notes of scopeKey (their private scope), the
// chat accounts they shared and (by cascade) contacts, sessions and OAuth grants. Household
// records stay.
func (a *Accounts) DeleteUser(ctx context.Context, id int64, scopeKey string) error {
	tx, err := a.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	for query, arg := range map[string]any{
		"DELETE FROM conversation WHERE chat IN (SELECT chat_key FROM contacts WHERE user_id = ?)":         id,
		"DELETE FROM conversation_summary WHERE chat IN (SELECT chat_key FROM contacts WHERE user_id = ?)": id,
		"DELETE FROM memories WHERE scope = ?":                                                             scopeKey,
		"DELETE FROM notes WHERE scope = ?":                                                                scopeKey,
	} {
		if _, err := tx.ExecContext(ctx, query, arg); err != nil {
			return err
		}
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM chat_shares WHERE EXISTS (SELECT 1 FROM contacts k
		WHERE k.user_id = ?1 AND k.channel = chat_shares.channel
		AND (k.phone_key = chat_shares.phone_key OR k.chat_key = chat_shares.chat_key))`, id); err != nil {
		return err
	}
	result, err := tx.ExecContext(ctx, "DELETE FROM users WHERE id = ?", id)
	if err != nil {
		return err
	}
	if n, _ := result.RowsAffected(); n == 0 {
		return domain.ErrNotFound
	}

	return tx.Commit()
}

// Sessions: only the token's hash is stored, so a leaked database leaks no live session.

// CreateSession stores a session for hours and purges the expired ones.
func (a *Accounts) CreateSession(ctx context.Context, tokenHash string, userID int64, hours int) error {
	if _, err := a.db.ExecContext(ctx, "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?, ?, datetime('now', ?))",
		tokenHash, userID, fmt.Sprintf("%+d hours", hours)); err != nil {
		return err
	}
	_, err := a.db.ExecContext(ctx, "DELETE FROM sessions WHERE expires_at <= datetime('now')")

	return err
}

func (a *Accounts) SessionUser(ctx context.Context, tokenHash string) (domain.User, error) {
	return scanUser(a.db.QueryRowContext(ctx, "SELECT "+userColumns+` FROM users JOIN sessions s ON s.user_id = users.id
		WHERE s.token_hash = ? AND s.expires_at > datetime('now')`, tokenHash))
}

func (a *Accounts) DeleteSession(ctx context.Context, tokenHash string) error {
	_, err := a.db.ExecContext(ctx, "DELETE FROM sessions WHERE token_hash = ?", tokenHash)

	return err
}

// DeleteOtherSessions ends every session of the user except the one holding keepHash.
func (a *Accounts) DeleteOtherSessions(ctx context.Context, userID int64, keepHash string) error {
	_, err := a.db.ExecContext(ctx, "DELETE FROM sessions WHERE user_id = ? AND token_hash <> ?", userID, keepHash)

	return err
}
