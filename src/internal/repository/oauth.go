package repository

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"

	"chatice/src/internal/domain"
)

// OAuth stores registered clients, single-use authorization codes and bearer tokens. Codes
// and tokens arrive hashed: a leaked database leaks no live grant.
type OAuth struct {
	db *sql.DB
}

func NewOAuth(db *sql.DB) *OAuth { return &OAuth{db: db} }

func minutes(n int) string { return fmt.Sprintf("%+d minutes", n) }

func (o *OAuth) CreateClient(ctx context.Context, c domain.OAuthClient) error {
	uris, err := json.Marshal(c.RedirectURIs)
	if err != nil {
		return err
	}
	_, err = o.db.ExecContext(ctx, "INSERT INTO oauth_clients (client_id, name, redirect_uris) VALUES (?, ?, ?)", c.ID, c.Name, uris)

	return err
}

func (o *OAuth) Client(ctx context.Context, id string) (domain.OAuthClient, error) {
	c := domain.OAuthClient{ID: id}
	var uris string
	err := o.db.QueryRowContext(ctx, "SELECT name, redirect_uris FROM oauth_clients WHERE client_id = ?", id).Scan(&c.Name, &uris)
	if errors.Is(err, sql.ErrNoRows) {
		return c, domain.ErrNotFound
	}
	if err != nil {
		return c, err
	}

	return c, json.Unmarshal([]byte(uris), &c.RedirectURIs)
}

func (o *OAuth) CreateCode(ctx context.Context, codeHash string, g domain.Grant, ttlMinutes int) error {
	_, err := o.db.ExecContext(ctx, `INSERT INTO oauth_codes (code_hash, client_id, user_id, redirect_uri, challenge, expires_at)
		VALUES (?, ?, ?, ?, ?, datetime('now', ?))`, codeHash, g.ClientID, g.UserID, g.RedirectURI, g.Challenge, minutes(ttlMinutes))

	return err
}

// TakeCode consumes a code: it is deleted whether or not it is still live. ErrNotFound when
// unknown, used or expired.
func (o *OAuth) TakeCode(ctx context.Context, codeHash string) (domain.Grant, error) {
	tx, err := o.db.BeginTx(ctx, nil)
	if err != nil {
		return domain.Grant{}, err
	}
	defer tx.Rollback()
	var g domain.Grant
	err = tx.QueryRowContext(ctx, `SELECT client_id, user_id, redirect_uri, challenge FROM oauth_codes
		WHERE code_hash = ? AND expires_at > datetime('now')`, codeHash).Scan(&g.ClientID, &g.UserID, &g.RedirectURI, &g.Challenge)
	if errors.Is(err, sql.ErrNoRows) {
		err = domain.ErrNotFound
	}
	if _, err := tx.ExecContext(ctx, "DELETE FROM oauth_codes WHERE code_hash = ? OR expires_at <= datetime('now')", codeHash); err != nil {
		return domain.Grant{}, err
	}
	if cerr := tx.Commit(); cerr != nil {
		return domain.Grant{}, cerr
	}

	return g, err
}

// TokenTTL are the lifetimes of access and refresh tokens, in minutes.
type TokenTTL struct{ Access, Refresh int }

func storeTokens(ctx context.Context, tx *sql.Tx, hashes domain.Tokens, clientID string, userID int64, ttl TokenTTL) error {
	for _, t := range []struct {
		hash, kind string
		ttl        int
	}{{hashes.Access, "access", ttl.Access}, {hashes.Refresh, "refresh", ttl.Refresh}} {
		if _, err := tx.ExecContext(ctx, `INSERT INTO oauth_tokens (token_hash, kind, client_id, user_id, expires_at)
			VALUES (?, ?, ?, ?, datetime('now', ?))`, t.hash, t.kind, clientID, userID, minutes(t.ttl)); err != nil {
			return err
		}
	}

	return nil
}

// StoreTokens keeps the hashes of a new token pair.
func (o *OAuth) StoreTokens(ctx context.Context, hashes domain.Tokens, clientID string, userID int64, ttl TokenTTL) error {
	tx, err := o.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err := storeTokens(ctx, tx, hashes, clientID, userID, ttl); err != nil {
		return err
	}

	return tx.Commit()
}

// Rotate swaps a live refresh token of clientID for a new pair (hashes); ErrNotFound when the
// old one is unknown, used, expired or another client's.
func (o *OAuth) Rotate(ctx context.Context, oldHash, clientID string, hashes domain.Tokens, ttl TokenTTL) error {
	tx, err := o.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	var userID int64
	err = tx.QueryRowContext(ctx, `SELECT user_id FROM oauth_tokens WHERE token_hash = ? AND kind = 'refresh'
		AND client_id = ? AND expires_at > datetime('now')`, oldHash, clientID).Scan(&userID)
	if errors.Is(err, sql.ErrNoRows) {
		return domain.ErrNotFound
	}
	if err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, "DELETE FROM oauth_tokens WHERE token_hash = ? OR expires_at <= datetime('now')", oldHash); err != nil {
		return err
	}
	if err := storeTokens(ctx, tx, hashes, clientID, userID, ttl); err != nil {
		return err
	}

	return tx.Commit()
}

// AccessUser is the user a live access token acts for.
func (o *OAuth) AccessUser(ctx context.Context, tokenHash string) (domain.User, error) {
	return scanUser(o.db.QueryRowContext(ctx, "SELECT "+userColumns+` FROM users JOIN oauth_tokens t ON t.user_id = users.id
		WHERE t.token_hash = ? AND t.kind = 'access' AND t.expires_at > datetime('now')`, tokenHash))
}
