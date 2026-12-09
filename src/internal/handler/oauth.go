package handler

import (
	"errors"
	"log/slog"
	"net/http"
	"net/url"
	"strings"

	"chatice/src/internal/domain"
)

// OAuth 2.1 for MCP and API clients: metadata (RFC 8414, RFC 9728), dynamic client registration
// (RFC 7591) and the token endpoint. The consent screen is a page of the app (/oauth/authorize),
// which checks the request and sends the decision through /api/oauth/authorize.

func (s *server) oauthRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /.well-known/oauth-protected-resource", s.protectedResource)
	mux.HandleFunc("GET /.well-known/oauth-protected-resource/mcp", s.protectedResource)
	mux.HandleFunc("GET /.well-known/oauth-authorization-server", s.authorizationServer)
	mux.HandleFunc("POST /oauth/register", s.register)
	mux.HandleFunc("POST /oauth/token", s.issueTokens)
	mux.HandleFunc("GET /api/oauth/authorize", s.consent)
	mux.HandleFunc("POST /api/oauth/authorize", s.decide)
}

func (s *server) protectedResource(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{
		"resource":                 s.PublicURL + "/mcp",
		"authorization_servers":    []string{s.PublicURL},
		"bearer_methods_supported": []string{"header"},
	})
}

func (s *server) authorizationServer(w http.ResponseWriter, r *http.Request) {
	base := s.PublicURL
	writeJSON(w, http.StatusOK, map[string]any{
		"issuer":                                base,
		"authorization_endpoint":                base + "/oauth/authorize",
		"token_endpoint":                        base + "/oauth/token",
		"registration_endpoint":                 base + "/oauth/register",
		"response_types_supported":              []string{"code"},
		"grant_types_supported":                 []string{"authorization_code", "refresh_token"},
		"code_challenge_methods_supported":      []string{"S256"},
		"token_endpoint_auth_methods_supported": []string{"none"},
	})
}

func oauthError(w http.ResponseWriter, status int, code, description string) {
	writeJSON(w, status, map[string]string{"error": code, "error_description": description})
}

func (s *server) register(w http.ResponseWriter, r *http.Request) {
	var in struct {
		RedirectURIs []string `json:"redirect_uris"`
		ClientName   string   `json:"client_name"`
	}
	if !decode(w, r, &in) {
		return
	}
	c, err := s.OAuth.Register(r.Context(), in.ClientName, in.RedirectURIs)
	if err != nil {
		oauthError(w, http.StatusBadRequest, "invalid_redirect_uri", err.Error())

		return
	}
	slog.InfoContext(r.Context(), "oauth client registered")
	writeJSON(w, http.StatusCreated, map[string]any{
		"client_id": c.ID, "client_name": c.Name, "redirect_uris": c.RedirectURIs,
		"token_endpoint_auth_method": "none", "grant_types": []string{"authorization_code", "refresh_token"},
		"response_types": []string{"code"},
	})
}

func authorizeRequest(q url.Values) domain.AuthorizeRequest {
	return domain.AuthorizeRequest{ResponseType: q.Get("response_type"), ClientID: q.Get("client_id"),
		RedirectURI: q.Get("redirect_uri"), CodeChallenge: q.Get("code_challenge"),
		CodeChallengeMethod: q.Get("code_challenge_method"), State: q.Get("state")}
}

// consent checks an authorization request for the consent screen and names its client.
func (s *server) consent(w http.ResponseWriter, r *http.Request) {
	if _, ok := s.signedIn(w, r); !ok {
		return
	}
	c, err := s.OAuth.Check(r.Context(), authorizeRequest(r.URL.Query()))
	if err != nil {
		fail(w, http.StatusBadRequest, "invalid_request: "+err.Error())

		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"client_name": c.Name})
}

// redirectWith is uri with params (and the request's state) added to its query.
func redirectWith(uri string, params url.Values, state string) string {
	if state != "" {
		params.Set("state", state)
	}
	sep := "?"
	if strings.Contains(uri, "?") {
		sep = "&"
	}

	return uri + sep + params.Encode()
}

// decide records the consent decision and says where the browser goes next: {"redirect": url}.
func (s *server) decide(w http.ResponseWriter, r *http.Request) {
	u, ok := s.signedIn(w, r)
	var in struct {
		domain.AuthorizeRequest
		Approve bool `json:"approve"`
	}
	if !ok || !decode(w, r, &in) {
		return
	}
	req := in.AuthorizeRequest
	if _, err := s.OAuth.Check(r.Context(), req); err != nil {
		fail(w, http.StatusBadRequest, "invalid_request: "+err.Error())

		return
	}
	if !in.Approve {
		slog.InfoContext(r.Context(), "oauth consent denied", "user", u.ID)
		writeJSON(w, http.StatusOK, map[string]string{"redirect": redirectWith(req.RedirectURI, url.Values{"error": {"access_denied"}}, req.State)})

		return
	}
	code, err := s.OAuth.Approve(r.Context(), req, u.ID)
	if err != nil {
		internal(w, r, err)

		return
	}
	slog.InfoContext(r.Context(), "oauth consent approved", "user", u.ID)
	writeJSON(w, http.StatusOK, map[string]string{"redirect": redirectWith(req.RedirectURI, url.Values{"code": {code}}, req.State)})
}

func (s *server) issueTokens(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 1<<16)
	if err := r.ParseForm(); err != nil {
		oauthError(w, http.StatusBadRequest, "invalid_request", "a form body is expected")

		return
	}
	f := r.PostForm
	grant := f.Get("grant_type")
	var tokens domain.Tokens
	var err error
	switch grant {
	case "authorization_code":
		tokens, err = s.OAuth.Exchange(r.Context(), f.Get("code"), f.Get("client_id"), f.Get("redirect_uri"), f.Get("code_verifier"))
	case "refresh_token":
		tokens, err = s.OAuth.Refresh(r.Context(), f.Get("refresh_token"), f.Get("client_id"))
	default:
		oauthError(w, http.StatusBadRequest, "unsupported_grant_type", "use authorization_code or refresh_token")

		return
	}
	if errors.Is(err, domain.ErrInvalidGrant) {
		slog.WarnContext(r.Context(), "oauth grant rejected", "grant", grant)
		oauthError(w, http.StatusBadRequest, "invalid_grant", strings.TrimSuffix(err.Error(), ": "+domain.ErrInvalidGrant.Error()))

		return
	}
	if err != nil {
		internal(w, r, err)

		return
	}
	slog.InfoContext(r.Context(), "oauth tokens issued", "grant", grant)
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, map[string]any{"access_token": tokens.Access, "token_type": "Bearer",
		"expires_in": 60 * 60, "refresh_token": tokens.Refresh})
}

// challenge is a 401 pointing clients at the protected resource metadata (RFC 9728).
func (s *server) challenge(w http.ResponseWriter) {
	w.Header().Set("WWW-Authenticate", `Bearer resource_metadata="`+s.PublicURL+`/.well-known/oauth-protected-resource"`)
	fail(w, http.StatusUnauthorized, "a valid bearer token is required")
}
