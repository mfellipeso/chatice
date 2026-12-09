package handler

import (
	"errors"
	"log/slog"
	"net/http"
	"slices"

	"chatice/src/internal/chat"
	"chatice/src/internal/domain"
	"chatice/src/internal/service"
)

func (s *server) profileRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /api/profile", s.profile)
	mux.HandleFunc("PUT /api/profile", s.saveProfile)
	mux.HandleFunc("PUT /api/profile/password", s.changePassword)
	mux.HandleFunc("PUT /api/profile/phones/{channel}", s.savePhone)
	mux.HandleFunc("POST /api/profile/phones/{channel}/code", s.sendCode)
	mux.HandleFunc("POST /api/profile/phones/{channel}/confirm", s.confirmPhone)
	mux.HandleFunc("GET /api/people", s.people)
}

// Channel is a chat channel and whether its bot runs (and so can send codes).
type Channel struct {
	Name string `json:"name"`
	On   bool   `json:"on"`
}

type profile struct {
	User     domain.User      `json:"user"`
	Contacts []domain.Contact `json:"contacts"`
	Channels []Channel        `json:"channels"`
}

func (s *server) profileOf(w http.ResponseWriter, r *http.Request, u domain.User) {
	contacts, err := s.Accounts.Contacts(r.Context(), u.ID)
	if err != nil {
		internal(w, r, err)

		return
	}
	channels := []Channel{}
	for _, c := range domain.Channels {
		channels = append(channels, Channel{c, s.Chat.On(c)})
	}
	writeJSON(w, http.StatusOK, profile{u, contacts, channels})
}

func (s *server) profile(w http.ResponseWriter, r *http.Request) {
	if u, ok := s.signedIn(w, r); ok {
		s.profileOf(w, r, u)
	}
}

func (s *server) saveProfile(w http.ResponseWriter, r *http.Request) {
	u, ok := s.signedIn(w, r)
	var in struct {
		DisplayName string `json:"display_name"`
		Locale      string `json:"locale"`
		Pronouns    string `json:"pronouns"`
	}
	if !ok || !decode(w, r, &in) {
		return
	}
	if !slices.Contains(append(domain.Pronouns, ""), in.Pronouns) {
		fail(w, http.StatusUnprocessableEntity, "unknown pronouns")

		return
	}
	_, err := s.Accounts.UpdateProfile(r.Context(), u.ID, in.DisplayName, in.Locale)
	if err == nil {
		err = s.Accounts.SetPronouns(r.Context(), u.ID, in.Pronouns)
	}
	if err == nil {
		u, err = s.Accounts.User(r.Context(), u.ID)
	}
	if err != nil {
		failErr(w, err)

		return
	}
	slog.InfoContext(r.Context(), "profile updated", "user", u.ID)
	s.profileOf(w, r, u)
}

func (s *server) changePassword(w http.ResponseWriter, r *http.Request) {
	u, ok := s.signedIn(w, r)
	var in struct{ Current, New string }
	if !ok || !decode(w, r, &in) {
		return
	}
	if _, err := s.Accounts.Authenticate(r.Context(), u.Username, in.Current); err != nil {
		slog.WarnContext(r.Context(), "password change rejected", "user", u.ID)
		fail(w, http.StatusForbidden, "the current password is wrong")

		return
	}
	if err := s.Accounts.ChangePassword(r.Context(), u.ID, in.New, s.token(r)); err != nil {
		failErr(w, err)

		return
	}
	slog.InfoContext(r.Context(), "password changed", "user", u.ID)
	w.WriteHeader(http.StatusNoContent)
}

// savePhone sets the user's phone on a channel (blank removes it); a new phone is unverified.
func (s *server) savePhone(w http.ResponseWriter, r *http.Request) {
	u, ok := s.signedIn(w, r)
	var in struct{ Phone string }
	if !ok || !decode(w, r, &in) {
		return
	}
	if _, err := s.Accounts.SetPhone(r.Context(), u.ID, r.PathValue("channel"), in.Phone); err != nil {
		failErr(w, err)

		return
	}
	s.profileOf(w, r, u)
}

// sendCode asks the channel's bot to send a confirmation code. The outcome is a status the
// app explains: code_sent, code_wait (one a minute), share_phone (share it with the bot
// first) or channel_off.
func (s *server) sendCode(w http.ResponseWriter, r *http.Request) {
	u, ok := s.signedIn(w, r)
	if !ok {
		return
	}
	status := "code_sent"
	switch err := s.Chat.SendCode(r.Context(), u, r.PathValue("channel")); {
	case err == nil:
	case errors.Is(err, service.ErrCodeNotIssued):
		status = "code_wait"
	case errors.Is(err, domain.ErrNotFound):
		status = "share_phone"
	case errors.Is(err, chat.ErrChannelOff):
		status = "channel_off"
	default:
		internal(w, r, err)

		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"status": status})
}

func (s *server) confirmPhone(w http.ResponseWriter, r *http.Request) {
	u, ok := s.signedIn(w, r)
	var in struct{ Code string }
	if !ok || !decode(w, r, &in) {
		return
	}
	channel := r.PathValue("channel")
	confirmed, err := s.Accounts.ConfirmCode(r.Context(), u.ID, channel, in.Code)
	if err != nil {
		internal(w, r, err)

		return
	}
	if !confirmed {
		slog.WarnContext(r.Context(), "phone confirmation failed", "user", u.ID, "channel", channel)
		fail(w, http.StatusUnprocessableEntity, "wrong or expired code")

		return
	}
	slog.InfoContext(r.Context(), "phone confirmed", "user", u.ID, "channel", channel)
	s.profileOf(w, r, u)
}

// people are the household's display names, the names person fields hold.
func (s *server) people(w http.ResponseWriter, r *http.Request) {
	if _, ok := s.caller(w, r); !ok {
		return
	}
	users, err := s.Accounts.Users(r.Context())
	if err != nil {
		internal(w, r, err)

		return
	}
	names := []string{}
	for _, u := range users {
		names = append(names, u.DisplayName)
	}
	writeJSON(w, http.StatusOK, names)
}
