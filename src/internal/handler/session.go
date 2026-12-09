package handler

import (
	"errors"
	"log/slog"
	"net/http"
	"strings"

	"chatice/src/internal/crypto"
	"chatice/src/internal/domain"
)

const (
	userSessionHours  = 24 * 30
	adminSessionHours = 12
)

// cookieName uses the __Host- prefix (Secure, Path=/, no Domain, enforced by browsers) when
// the site is secure.
func (s *server) cookieName() string {
	if s.secure {
		return "__Host-chatice"
	}

	return "chatice"
}

func (s *server) setCookie(w http.ResponseWriter, token string, hours int) {
	http.SetCookie(w, &http.Cookie{Name: s.cookieName(), Value: token, Path: "/", HttpOnly: true, Secure: s.secure,
		SameSite: http.SameSiteStrictMode, MaxAge: max(hours*3600, -1)})
}

// token is the session cookie's value; "" without one.
func (s *server) token(r *http.Request) string {
	c, err := r.Cookie(s.cookieName())
	if err != nil {
		return ""
	}

	return c.Value
}

// signedIn is the household user of the session cookie; false after replying 401.
func (s *server) signedIn(w http.ResponseWriter, r *http.Request) (domain.User, bool) {
	u, err := s.Accounts.SessionUser(r.Context(), s.token(r))
	if err != nil {
		if !errors.Is(err, domain.ErrNotFound) {
			internal(w, r, err)

			return u, false
		}
		fail(w, http.StatusUnauthorized, "sign in first")

		return u, false
	}

	return u, true
}

// caller is the household user of the session cookie or, for API clients, of an OAuth
// bearer token; false after replying 401.
func (s *server) caller(w http.ResponseWriter, r *http.Request) (domain.User, bool) {
	if token, ok := bearerToken(r); ok {
		u, err := s.OAuth.User(r.Context(), token)
		if err != nil {
			s.challenge(w)

			return u, false
		}

		return u, true
	}

	return s.signedIn(w, r)
}

func bearerToken(r *http.Request) (string, bool) {
	token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")

	return strings.TrimSpace(token), ok
}

func (s *server) sessionRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /api/session", s.session)
	mux.HandleFunc("POST /api/login", s.login)
	mux.HandleFunc("POST /api/logout", s.logout)
}

// session says who is signed in: {"user": ...} or {"admin": true}.
func (s *server) session(w http.ResponseWriter, r *http.Request) {
	subject, err := s.Accounts.Session(r.Context(), s.token(r))
	switch {
	case errors.Is(err, domain.ErrNotFound):
		fail(w, http.StatusUnauthorized, "sign in first")
	case err != nil:
		internal(w, r, err)
	case subject.Admin:
		writeJSON(w, http.StatusOK, map[string]bool{"admin": true})
	default:
		u, err := s.Accounts.User(r.Context(), subject.UserID)
		if err != nil {
			internal(w, r, err)

			return
		}
		writeJSON(w, http.StatusOK, map[string]domain.User{"user": u})
	}
}

func (s *server) startSession(w http.ResponseWriter, r *http.Request, subject domain.Subject, hours int) bool {
	token, err := s.Accounts.StartSession(r.Context(), subject, hours)
	if err != nil {
		internal(w, r, err)

		return false
	}
	s.setCookie(w, token, hours)

	return true
}

func (s *server) login(w http.ResponseWriter, r *http.Request) {
	var in struct{ Username, Password string }
	if !decode(w, r, &in) {
		return
	}
	u, err := s.Accounts.Authenticate(r.Context(), strings.ToLower(strings.TrimSpace(in.Username)), in.Password)
	if errors.Is(err, domain.ErrBadCredentials) {
		slog.WarnContext(r.Context(), "login failed")
		fail(w, http.StatusUnauthorized, err.Error())

		return
	}
	if err != nil {
		internal(w, r, err)

		return
	}
	if s.startSession(w, r, domain.Subject{UserID: u.ID}, userSessionHours) {
		slog.InfoContext(r.Context(), "login", "user", u.ID)
		writeJSON(w, http.StatusOK, map[string]domain.User{"user": u})
	}
}

// logout ends the session, a user's or the admin's.
func (s *server) logout(w http.ResponseWriter, r *http.Request) {
	if token := s.token(r); token != "" {
		if err := s.Accounts.EndSession(r.Context(), token); err != nil {
			internal(w, r, err)

			return
		}
	}
	s.setCookie(w, "", -1)
	w.WriteHeader(http.StatusNoContent)
}

// isAdmin: the session cookie is the admin's.
func (s *server) isAdmin(r *http.Request) bool {
	subject, err := s.Accounts.Session(r.Context(), s.token(r))

	return err == nil && subject.Admin
}

// verifyAdmin checks the admin password at the cost of a user login.
func (s *server) verifyAdmin(password string) bool {
	return s.adminHash != "" && crypto.VerifyPassword(password, s.adminHash)
}
