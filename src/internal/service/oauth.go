package service

import (
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"errors"
	"fmt"
	"slices"
	"strings"

	"chatice/src/internal/crypto"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
)

// OAuth is an OAuth 2.1 authorization server for MCP and API clients: dynamic registration
// (RFC 7591) of public clients, authorization code with PKCE S256 only, and rotating refresh
// tokens. Tokens act as the household user who approved the consent screen.
type OAuth struct {
	repo *repository.OAuth
}

func NewOAuth(repo *repository.OAuth) *OAuth { return &OAuth{repo: repo} }

const (
	CodeTTLMinutes    = 10
	AccessTTLMinutes  = 60
	RefreshTTLMinutes = 60 * 24 * 30
)

var ttl = repository.TokenTTL{Access: AccessTTLMinutes, Refresh: RefreshTTLMinutes}

// acceptableRedirect: https anywhere, plain http only on loopback (native apps), and private
// schemes with a dot (com.example.app:/cb) for desktop apps.
func acceptableRedirect(uri string) bool {
	scheme, rest, ok := strings.Cut(uri, "://")
	if !ok {
		return false
	}
	host, _, _ := strings.Cut(rest, "/")
	host, _, _ = strings.Cut(host, "?")
	host, _, _ = strings.Cut(host, "#")
	if i := strings.LastIndex(host, ":"); i >= 0 && !strings.HasSuffix(host, "]") {
		host = host[:i]
	}
	switch scheme {
	case "https":
		return host != ""
	case "http":
		return host == "localhost" || host == "127.0.0.1" || host == "[::1]"
	}

	return strings.Contains(scheme, ".") && strings.Trim(strings.ToLower(scheme), "abcdefghijklmnopqrstuvwxyz0123456789+-.") == ""
}

// Register adds a public client; its name is trimmed to 80 characters.
func (o *OAuth) Register(ctx context.Context, name string, redirectURIs []string) (domain.OAuthClient, error) {
	if len(redirectURIs) == 0 || slices.ContainsFunc(redirectURIs, func(u string) bool { return !acceptableRedirect(u) }) {
		return domain.OAuthClient{}, errors.New("redirect_uris must be https or loopback http")
	}
	name = strings.TrimSpace(name)
	if name == "" {
		name = "MCP client"
	}
	if r := []rune(name); len(r) > 80 {
		name = string(r[:80])
	}
	c := domain.OAuthClient{ID: crypto.RandomToken(), Name: name, RedirectURIs: redirectURIs}

	return c, o.repo.CreateClient(ctx, c)
}

// Check validates an authorization request and returns its client; the error says what is wrong.
func (o *OAuth) Check(ctx context.Context, r domain.AuthorizeRequest) (domain.OAuthClient, error) {
	c, err := o.repo.Client(ctx, r.ClientID)
	switch {
	case errors.Is(err, domain.ErrNotFound):
		return c, errors.New("unknown client_id")
	case err != nil:
		return c, err
	case !slices.Contains(c.RedirectURIs, r.RedirectURI):
		return c, errors.New("redirect_uri is not registered for this client")
	case r.ResponseType != "code":
		return c, errors.New("response_type must be code")
	case len(r.CodeChallenge) < 43 || len(r.CodeChallenge) > 128:
		return c, errors.New("code_challenge is required")
	case r.CodeChallengeMethod != "S256":
		return c, errors.New("code_challenge_method must be S256")
	}

	return c, nil
}

// Approve issues a single-use code for a checked request, acting as userID.
func (o *OAuth) Approve(ctx context.Context, r domain.AuthorizeRequest, userID int64) (string, error) {
	if _, err := o.Check(ctx, r); err != nil {
		return "", err
	}
	code := crypto.RandomToken()
	g := domain.Grant{ClientID: r.ClientID, UserID: userID, RedirectURI: r.RedirectURI, Challenge: r.CodeChallenge}

	return code, o.repo.CreateCode(ctx, crypto.SHA256Hex(code), g, CodeTTLMinutes)
}

func s256(verifier string) string {
	sum := sha256.Sum256([]byte(verifier))

	return base64.RawURLEncoding.EncodeToString(sum[:])
}

func newTokens() (plain, hashed domain.Tokens) {
	plain = domain.Tokens{Access: crypto.RandomToken(), Refresh: crypto.RandomToken()}

	return plain, domain.Tokens{Access: crypto.SHA256Hex(plain.Access), Refresh: crypto.SHA256Hex(plain.Refresh)}
}

// Exchange trades a code for tokens; the code must match its client, redirect URI and verifier.
func (o *OAuth) Exchange(ctx context.Context, code, clientID, redirectURI, verifier string) (domain.Tokens, error) {
	g, err := o.repo.TakeCode(ctx, crypto.SHA256Hex(code))
	if errors.Is(err, domain.ErrNotFound) {
		return domain.Tokens{}, fmt.Errorf("unknown, used or expired code: %w", domain.ErrInvalidGrant)
	}
	if err != nil {
		return domain.Tokens{}, err
	}
	if g.ClientID != clientID || g.RedirectURI != redirectURI || subtle.ConstantTimeCompare([]byte(s256(verifier)), []byte(g.Challenge)) != 1 {
		return domain.Tokens{}, fmt.Errorf("code does not match client, redirect_uri or code_verifier: %w", domain.ErrInvalidGrant)
	}
	plain, hashed := newTokens()

	return plain, o.repo.StoreTokens(ctx, hashed, clientID, g.UserID, ttl)
}

// Refresh rotates a refresh token: the old one stops working.
func (o *OAuth) Refresh(ctx context.Context, refresh, clientID string) (domain.Tokens, error) {
	plain, hashed := newTokens()
	err := o.repo.Rotate(ctx, crypto.SHA256Hex(refresh), clientID, hashed, ttl)
	if errors.Is(err, domain.ErrNotFound) {
		return domain.Tokens{}, fmt.Errorf("unknown, used or expired refresh token: %w", domain.ErrInvalidGrant)
	}

	return plain, err
}

// User is the user a live access token acts for; ErrNotFound otherwise.
func (o *OAuth) User(ctx context.Context, accessToken string) (domain.User, error) {
	return o.repo.AccessUser(ctx, crypto.SHA256Hex(accessToken))
}
