package repository

import (
	"context"
	"database/sql"
	"errors"

	"github.com/ncruces/go-sqlite3"

	"chatice/src/internal/domain"
)

// StoredContact is a contact row; Phone is sealed.
type StoredContact struct {
	Channel  string
	Phone    string
	Verified bool
	Pending  bool
}

func (a *Accounts) Contacts(ctx context.Context, userID int64) ([]StoredContact, error) {
	rows, err := a.db.QueryContext(ctx, `SELECT channel, phone, verified, code_hash IS NOT NULL AND code_expires_at > datetime('now')
		FROM contacts WHERE user_id = ? ORDER BY channel`, userID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []StoredContact
	for rows.Next() {
		var c StoredContact
		if err := rows.Scan(&c.Channel, &c.Phone, &c.Verified, &c.Pending); err != nil {
			return nil, err
		}
		out = append(out, c)
	}

	return out, rows.Err()
}

// PhoneKey is the blind index of the user's phone on channel; "" when none is set.
func (a *Accounts) PhoneKey(ctx context.Context, userID int64, channel string) (string, error) {
	var key string
	err := a.db.QueryRowContext(ctx, "SELECT phone_key FROM contacts WHERE user_id = ? AND channel = ?", userID, channel).Scan(&key)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}

	return key, err
}

// SetContact saves a new, unverified phone (sealed, with its blind index).
func (a *Accounts) SetContact(ctx context.Context, userID int64, channel, sealedPhone, phoneKey string) error {
	_, err := a.db.ExecContext(ctx, `INSERT INTO contacts (user_id, channel, phone, phone_key) VALUES (?, ?, ?, ?)
		ON CONFLICT (user_id, channel) DO UPDATE SET phone = excluded.phone, phone_key = excluded.phone_key,
		chat_key = NULL, verified = 0, code_hash = NULL, code_expires_at = NULL, code_attempts = 0`,
		userID, channel, sealedPhone, phoneKey)

	return err
}

func (a *Accounts) RemoveContact(ctx context.Context, userID int64, channel string) error {
	_, err := a.db.ExecContext(ctx, "DELETE FROM contacts WHERE user_id = ? AND channel = ?", userID, channel)

	return err
}

// StoreCode keeps a code's hash for 15 minutes on an unverified contact, at most once a minute.
// False when the contact is verified, missing or a code went out less than a minute ago.
func (a *Accounts) StoreCode(ctx context.Context, userID int64, channel, codeHash string) (bool, error) {
	result, err := a.db.ExecContext(ctx, `UPDATE contacts SET code_hash = ?, code_expires_at = datetime('now', '+15 minutes'),
		code_attempts = 0 WHERE user_id = ? AND channel = ? AND verified = 0
		AND (code_expires_at IS NULL OR code_expires_at < datetime('now', '+14 minutes'))`, codeHash, userID, channel)
	if err != nil {
		return false, err
	}
	n, err := result.RowsAffected()

	return n == 1, err
}

// Confirm verifies the contact when codeHash matches its live code (within maxAttempts), counting
// a wrong try otherwise. False when it does not match or someone else confirmed the phone first.
// The chat account moves to this contact and other claims of the phone are dropped.
func (a *Accounts) Confirm(ctx context.Context, userID int64, channel, codeHash string, maxAttempts int) (bool, error) {
	tx, err := a.db.BeginTx(ctx, nil)
	if err != nil {
		return false, err
	}
	defer tx.Rollback()
	const pending = `user_id = ?1 AND channel = ?2 AND code_hash IS NOT NULL
		AND code_expires_at > datetime('now') AND code_attempts < ?3`
	var matches bool
	if err := tx.QueryRowContext(ctx, "SELECT EXISTS (SELECT 1 FROM contacts WHERE "+pending+" AND code_hash = ?4)",
		userID, channel, maxAttempts, codeHash).Scan(&matches); err != nil {
		return false, err
	}
	if !matches {
		if _, err := tx.ExecContext(ctx, "UPDATE contacts SET code_attempts = code_attempts + 1 WHERE "+pending, userID, channel, maxAttempts); err != nil {
			return false, err
		}

		return false, tx.Commit()
	}
	if _, err := tx.ExecContext(ctx, `UPDATE contacts SET verified = 0 WHERE channel = ?2 AND user_id <> ?1
		AND chat_key = (SELECT chat_key FROM contacts WHERE user_id = ?1 AND channel = ?2)`, userID, channel); err != nil {
		return false, err
	}
	// The unique index refuses a phone another user confirmed first.
	_, err = tx.ExecContext(ctx, "UPDATE contacts SET verified = 1, code_hash = NULL WHERE user_id = ? AND channel = ?", userID, channel)
	if errors.Is(err, sqlite3.CONSTRAINT_UNIQUE) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM contacts WHERE channel = ?2 AND user_id <> ?1 AND verified = 0
		AND phone_key = (SELECT phone_key FROM contacts WHERE user_id = ?1 AND channel = ?2)`, userID, channel); err != nil {
		return false, err
	}

	return true, tx.Commit()
}

// UserByChat is the user behind the verified contact of a chat account.
func (a *Accounts) UserByChat(ctx context.Context, channel, chatKey string) (domain.User, error) {
	return scanUser(a.db.QueryRowContext(ctx, "SELECT "+userColumns+` FROM users JOIN contacts k ON k.user_id = users.id
		WHERE k.channel = ? AND k.verified = 1 AND k.chat_key = ?`, channel, chatKey))
}

// Share remembers that a chat account (chat sealed) shared a phone; one phone per account.
func (a *Accounts) Share(ctx context.Context, channel, phoneKey, chatKey, sealedChat string) error {
	tx, err := a.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.ExecContext(ctx, "DELETE FROM chat_shares WHERE channel = ? AND (phone_key = ? OR chat_key = ?)", channel, phoneKey, chatKey); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, "INSERT INTO chat_shares (channel, phone_key, chat_key, chat) VALUES (?, ?, ?, ?)", channel, phoneKey, chatKey, sealedChat); err != nil {
		return err
	}

	return tx.Commit()
}

// LinkShare ties the user's contact to the chat account that shared its phone and returns that
// account's sealed address; ErrNotFound until the phone was shared.
func (a *Accounts) LinkShare(ctx context.Context, userID int64, channel string) (string, error) {
	var chatKey, chat sql.NullString
	err := a.db.QueryRowContext(ctx, `SELECT s.chat_key, s.chat FROM contacts k
		JOIN chat_shares s ON s.channel = k.channel AND s.phone_key = k.phone_key
		WHERE k.user_id = ? AND k.channel = ?`, userID, channel).Scan(&chatKey, &chat)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return "", err
	}
	if _, err := a.db.ExecContext(ctx, "UPDATE contacts SET chat_key = ? WHERE user_id = ? AND channel = ?", chatKey, userID, channel); err != nil {
		return "", err
	}
	if !chat.Valid {
		return "", domain.ErrNotFound
	}

	return chat.String, nil
}

// ChatKeys are the blind indexes of the user's linked chat accounts: their private chats.
func (a *Accounts) ChatKeys(ctx context.Context, userID int64) ([]string, error) {
	rows, err := a.db.QueryContext(ctx, "SELECT chat_key FROM contacts WHERE user_id = ? AND chat_key IS NOT NULL", userID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var keys []string
	for rows.Next() {
		var k string
		if err := rows.Scan(&k); err != nil {
			return nil, err
		}
		keys = append(keys, k)
	}

	return keys, rows.Err()
}
