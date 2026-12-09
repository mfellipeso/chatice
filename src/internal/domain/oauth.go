package domain

import "errors"

// ErrInvalidGrant: an unknown, used or expired code or refresh token, or one that does not
// match the client, redirect URI or PKCE verifier.
var ErrInvalidGrant = errors.New("invalid grant")

// OAuthClient is a dynamically registered public client (RFC 7591).
type OAuthClient struct {
	ID           string   `json:"client_id"`
	Name         string   `json:"client_name"`
	RedirectURIs []string `json:"redirect_uris"`
}

// Grant is what an authorization code was issued for.
type Grant struct {
	ClientID    string
	UserID      int64
	RedirectURI string
	Challenge   string
}

// AuthorizeRequest is an OAuth authorization request (code flow with PKCE S256 only).
type AuthorizeRequest struct {
	ResponseType        string `json:"response_type"`
	ClientID            string `json:"client_id"`
	RedirectURI         string `json:"redirect_uri"`
	CodeChallenge       string `json:"code_challenge"`
	CodeChallengeMethod string `json:"code_challenge_method"`
	State               string `json:"state"`
}

// Tokens are a fresh bearer access token and its rotating refresh token.
type Tokens struct {
	Access  string
	Refresh string
}
