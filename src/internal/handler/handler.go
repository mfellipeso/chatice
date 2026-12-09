// Package handler is the HTTP adapter, a Backend-for-Frontend (RFC 10017): the browser app
// holds an HttpOnly session cookie and no tokens; JSON under /api; OAuth for MCP and API
// clients; the built app for every other path. Handlers decode, call a service, encode.
package handler

import (
	"context"
	"encoding/json"
	"errors"
	"io/fs"
	"log/slog"
	"net/http"
	"strings"
	"time"

	"chatice/src/internal/chat"
	"chatice/src/internal/domain"
	"chatice/src/internal/service"
)

// Deps are what the handlers call.
type Deps struct {
	Accounts *service.Accounts
	OAuth    *service.OAuth
	Tools    *service.Tools
	Chat     *chat.Service
	Settings *service.Settings
	// CheckAI asks an AI a short question, so a wrong key or model shows before it is kept.
	CheckAI func(ctx context.Context, ai domain.AI) error
	// UseAI switches the agent to an AI.
	UseAI func(ai domain.AI) error
	// UseTelegram checks a bot token and runs the bot with it (blank stops it); it returns the
	// bot's username.
	UseTelegram func(ctx context.Context, token string) (string, error)
	// PublicURL is the base URL people use: OAuth issuer, MCP resource, cookie security.
	PublicURL string
	// App is the built browser app.
	App fs.FS
}

type server struct {
	Deps
	secure bool
}

// New is every route behind cross-origin protection and request logging.
func New(d Deps) http.Handler {
	s := &server{Deps: d, secure: secureURL(d.PublicURL)}
	mux := http.NewServeMux()
	s.sessionRoutes(mux)
	s.profileRoutes(mux)
	s.adminRoutes(mux)
	s.householdRoutes(mux)
	s.oauthRoutes(mux)
	mux.Handle("POST /mcp", s.bearer(s.mcp()))
	mux.Handle("GET /", s.app())

	// Second line after SameSite=Strict: state-changing requests must not come from another
	// site (Sec-Fetch-Site, Origin against Host). OAuth's machine endpoints and MCP are
	// called cross-site by design and use no cookie.
	csrf := http.NewCrossOriginProtection()
	for _, p := range []string{"POST /oauth/token", "POST /oauth/register", "POST /mcp"} {
		csrf.AddInsecureBypassPattern(p)
	}

	return logRequests(csrf.Handler(mux))
}

type recorder struct {
	http.ResponseWriter
	status int
}

func (r *recorder) WriteHeader(status int) {
	r.status = status
	r.ResponseWriter.WriteHeader(status)
}

func (r *recorder) Unwrap() http.ResponseWriter { return r.ResponseWriter }

// logRequests logs method, path (never the query: it may hold searches or OAuth codes),
// status and duration.
func logRequests(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		start := time.Now()
		rec := &recorder{ResponseWriter: w, status: http.StatusOK}
		next.ServeHTTP(rec, r)
		level := slog.LevelInfo
		if rec.status >= 500 {
			level = slog.LevelError
		}
		slog.Log(r.Context(), level, "http request", "method", r.Method, "path", r.URL.Path, "status", rec.status, "ms", time.Since(start).Milliseconds())
	})
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(v)
}

// fail is an error reply: {"errors": [message]}.
func fail(w http.ResponseWriter, status int, message string) {
	writeJSON(w, status, map[string][]string{"errors": {message}})
}

// failErr replies to a service error: missing things are 404, conflicts 409, other refusals
// (bad values) 422 with their message; anything unexpected is a logged 500.
func failErr(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, domain.ErrNotFound), errors.Is(err, service.ErrUnknownTool):
		fail(w, http.StatusNotFound, err.Error())
	case errors.Is(err, domain.ErrTaken), errors.Is(err, domain.ErrNotEnough):
		fail(w, http.StatusConflict, err.Error())
	default:
		fail(w, http.StatusUnprocessableEntity, err.Error())
	}
}

func internal(w http.ResponseWriter, r *http.Request, err error) {
	slog.ErrorContext(r.Context(), "request failed", "path", r.URL.Path, "error", err.Error())
	fail(w, http.StatusInternalServerError, "internal error")
}

// decode reads a JSON body (at most 1 MB) into v; false after replying 400.
func decode(w http.ResponseWriter, r *http.Request, v any) bool {
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(v); err != nil {
		fail(w, http.StatusBadRequest, "invalid JSON: "+err.Error())

		return false
	}

	return true
}

// secureURL: over https, or on localhost (which browsers treat as secure), cookies can be
// Secure. Plain http elsewhere (e.g. a Tailscale host, encrypted by WireGuard) cannot.
func secureURL(u string) bool {
	if strings.HasPrefix(u, "https://") {
		return true
	}
	for _, p := range []string{"http://localhost", "http://127.0.0.1"} {
		if rest, ok := strings.CutPrefix(u, p); ok && (rest == "" || rest[0] == ':' || rest[0] == '/') {
			return true
		}
	}

	return false
}
