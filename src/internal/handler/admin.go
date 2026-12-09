package handler

import (
	"log/slog"
	"net/http"
	"strconv"
	"strings"

	"chatice/src/internal/domain"
)

// The admin area: one password from ADMIN_PASSWORD (not a user account), only to register and
// remove household users. Nobody signs up on their own.

func (s *server) adminRoutes(mux *http.ServeMux) {
	mux.HandleFunc("POST /api/admin/login", s.adminLogin)
	mux.HandleFunc("GET /api/admin/users", s.admin(s.listUsers))
	mux.HandleFunc("POST /api/admin/users", s.admin(s.createUser))
	mux.HandleFunc("DELETE /api/admin/users/{id}", s.admin(s.deleteUser))
}

// admin lets only the admin's session through.
func (s *server) admin(next http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if !s.isAdmin(r) {
			fail(w, http.StatusForbidden, "admin only")

			return
		}
		next(w, r)
	}
}

func (s *server) adminLogin(w http.ResponseWriter, r *http.Request) {
	var in struct{ Password string }
	if !decode(w, r, &in) {
		return
	}
	if s.adminHash == "" {
		fail(w, http.StatusServiceUnavailable, "the admin area is off: set ADMIN_PASSWORD")

		return
	}
	if !s.verifyAdmin(in.Password) {
		slog.WarnContext(r.Context(), "admin login failed")
		fail(w, http.StatusUnauthorized, "wrong password")

		return
	}
	if s.startSession(w, r, domain.Subject{Admin: true}, adminSessionHours) {
		slog.InfoContext(r.Context(), "admin login")
		w.WriteHeader(http.StatusNoContent)
	}
}

type member struct {
	domain.User
	Contacts []domain.Contact `json:"contacts"`
}

func (s *server) listUsers(w http.ResponseWriter, r *http.Request) {
	users, err := s.Accounts.Users(r.Context())
	if err != nil {
		internal(w, r, err)

		return
	}
	members := []member{}
	for _, u := range users {
		contacts, err := s.Accounts.Contacts(r.Context(), u.ID)
		if err != nil {
			internal(w, r, err)

			return
		}
		members = append(members, member{u, contacts})
	}
	writeJSON(w, http.StatusOK, members)
}

func (s *server) createUser(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Username    string `json:"username"`
		DisplayName string `json:"display_name"`
		Locale      string `json:"locale"`
		Pronouns    string `json:"pronouns"`
		Password    string `json:"password"`
		Telegram    string `json:"telegram"`
	}
	if !decode(w, r, &in) {
		return
	}
	ctx := r.Context()
	u, err := s.Accounts.CreateUser(ctx, domain.NewUser{Username: strings.TrimSpace(in.Username), DisplayName: in.DisplayName, Locale: in.Locale})
	if err != nil {
		failErr(w, err)

		return
	}
	// The rest can still refuse a value: then the user is not kept half made.
	err = s.Accounts.SetPassword(ctx, u.ID, in.Password)
	if err == nil {
		err = s.Accounts.SetPronouns(ctx, u.ID, in.Pronouns)
	}
	if err == nil {
		_, err = s.Accounts.SetPhone(ctx, u.ID, domain.Telegram, in.Telegram)
	}
	if err == nil {
		u, err = s.Accounts.User(ctx, u.ID)
	}
	if err != nil {
		if derr := s.Accounts.DeleteUser(ctx, u.ID); derr != nil {
			internal(w, r, derr)

			return
		}
		failErr(w, err)

		return
	}
	slog.InfoContext(ctx, "user created by admin", "user", u.ID)
	w.Header().Set("Location", "/api/admin/users/"+strconv.FormatInt(u.ID, 10))
	writeJSON(w, http.StatusCreated, u)
}

func (s *server) deleteUser(w http.ResponseWriter, r *http.Request) {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil {
		fail(w, http.StatusNotFound, "no such user")

		return
	}
	if err := s.Accounts.DeleteUser(r.Context(), id); err != nil {
		failErr(w, err)

		return
	}
	slog.InfoContext(r.Context(), "user deleted by admin", "user", id)
	w.WriteHeader(http.StatusNoContent)
}
