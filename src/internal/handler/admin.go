package handler

import (
	"cmp"
	"errors"
	"log/slog"
	"net/http"
	"slices"
	"strconv"
	"strings"

	"chatice/src/internal/agent"
	"chatice/src/internal/domain"
	"chatice/src/internal/service"
)

// The admin area: household users with the admin flag register and remove members and set the
// AI and the bot token. The first visit to a fresh app makes the first admin (setup).

func (s *server) adminRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /api/setup", s.setupState)
	mux.HandleFunc("POST /api/setup", s.setup)
	mux.HandleFunc("GET /api/admin/users", s.admin(s.listUsers))
	mux.HandleFunc("POST /api/admin/users", s.admin(s.createUser))
	mux.HandleFunc("DELETE /api/admin/users/{id}", s.admin(s.deleteUser))
	mux.HandleFunc("GET /api/admin/settings", s.admin(s.settings))
	mux.HandleFunc("POST /api/admin/ais", s.admin(s.addAI))
	mux.HandleFunc("PUT /api/admin/ais/active", s.admin(s.activateAI))
	mux.HandleFunc("DELETE /api/admin/ais/{id}", s.admin(s.removeAI))
	mux.HandleFunc("PUT /api/admin/telegram", s.admin(s.setTelegram))
	mux.HandleFunc("PUT /api/admin/telegram/enabled", s.admin(s.switchTelegram))
}

type adminHandler func(w http.ResponseWriter, r *http.Request, admin domain.User)

// admin lets only an admin's session through.
func (s *server) admin(next adminHandler) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		u, ok := s.signedIn(w, r)
		if !ok {
			return
		}
		if !u.Admin {
			fail(w, http.StatusForbidden, "admin only")

			return
		}
		next(w, r, u)
	}
}

func (s *server) setupState(w http.ResponseWriter, r *http.Request) {
	needed, err := s.Accounts.NeedsSetup(r.Context())
	if err != nil {
		internal(w, r, err)

		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{"needed": needed})
}

// setup makes the first admin and signs them in; refused once the app has one.
func (s *server) setup(w http.ResponseWriter, r *http.Request) {
	var in struct {
		domain.NewUser
		Password string `json:"password"`
	}
	if !decode(w, r, &in) {
		return
	}
	u, err := s.Accounts.Setup(r.Context(), in.NewUser, in.Password)
	if errors.Is(err, service.ErrSetupDone) {
		fail(w, http.StatusConflict, err.Error())

		return
	}
	if err != nil {
		failErr(w, err)

		return
	}
	slog.InfoContext(r.Context(), "admin set up", "user", u.ID)
	if s.startSession(w, r, u.ID) {
		writeJSON(w, http.StatusCreated, map[string]domain.User{"user": u})
	}
}

type member struct {
	domain.User
	Contacts []domain.Contact `json:"contacts"`
}

func (s *server) listUsers(w http.ResponseWriter, r *http.Request, _ domain.User) {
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

func (s *server) createUser(w http.ResponseWriter, r *http.Request, _ domain.User) {
	var in struct {
		domain.NewUser
		Password string `json:"password"`
		Telegram string `json:"telegram"`
	}
	if !decode(w, r, &in) {
		return
	}
	ctx := r.Context()
	u, err := s.Accounts.CreateUser(ctx, in.NewUser)
	if err != nil {
		failErr(w, err)

		return
	}
	// The rest can still refuse a value: then the user is not kept half made.
	err = s.Accounts.SetPassword(ctx, u.ID, in.Password)
	if err == nil {
		_, err = s.Accounts.SetPhone(ctx, u.ID, domain.Telegram, in.Telegram)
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

func (s *server) deleteUser(w http.ResponseWriter, r *http.Request, admin domain.User) {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil {
		fail(w, http.StatusNotFound, "no such user")

		return
	}
	if id == admin.ID {
		fail(w, http.StatusConflict, "admins cannot delete themselves")

		return
	}
	if err := s.Accounts.DeleteUser(r.Context(), id); err != nil {
		failErr(w, err)

		return
	}
	slog.InfoContext(r.Context(), "user deleted by admin", "user", id)
	w.WriteHeader(http.StatusNoContent)
}

// settings are the AI and the bot. Keys and tokens are never sent back, only their last
// characters (service.Hint), to tell that one is saved.
func (s *server) settings(w http.ResponseWriter, r *http.Request, _ domain.User) {
	ctx := r.Context()
	ais, err := s.Settings.AIs(ctx)
	if err != nil {
		internal(w, r, err)

		return
	}
	bot, err := s.Settings.Telegram(ctx)
	if err != nil {
		internal(w, r, err)

		return
	}
	type aiView struct {
		ID       int64  `json:"id"`
		Provider string `json:"provider"`
		Model    string `json:"model"`
		KeySet   bool   `json:"key_set"`
		KeyHint  string `json:"key_hint"`
		Active   bool   `json:"active"`
	}
	list := []aiView{}
	for _, ai := range ais.List {
		list = append(list, aiView{ai.ID, ai.Provider, ai.Model, ai.APIKey != "", service.Hint(ai.APIKey), ai.ID == ais.Active})
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"providers": agent.Providers,
		"ais":       list,
		"telegram": map[string]any{
			"token_set": bot.Token != "", "token_hint": service.Hint(bot.Token), "bot": bot.Username,
			"enabled": bot.Token != "" && !bot.Off, "on": s.Chat.On(domain.Telegram),
		},
	})
}

// addAI keeps a new AI once it answers a short question; a blank model is the provider's
// default. The first one added becomes the one the agent uses.
func (s *server) addAI(w http.ResponseWriter, r *http.Request, _ domain.User) {
	var in domain.AI
	if !decode(w, r, &in) {
		return
	}
	ctx := r.Context()
	i := slices.IndexFunc(agent.Providers, func(p agent.Provider) bool { return p.ID == in.Provider })
	if i < 0 {
		fail(w, http.StatusUnprocessableEntity, agent.ErrUnknownProvider.Error())

		return
	}
	in.ID, in.Model, in.APIKey = 0, cmp.Or(strings.TrimSpace(in.Model), agent.Providers[i].Model), strings.TrimSpace(in.APIKey)
	if err := s.CheckAI(ctx, in); err != nil {
		slog.WarnContext(ctx, "ai check failed", "provider", in.Provider, "model", in.Model, "error", err.Error())
		fail(w, http.StatusUnprocessableEntity, err.Error())

		return
	}
	ai, err := s.Settings.AddAI(ctx, in)
	if err != nil {
		internal(w, r, err)

		return
	}
	if ais, err := s.Settings.AIs(ctx); err != nil || ais.Active == ai.ID {
		if err == nil {
			err = s.UseAI(ai)
		}
		if err != nil {
			internal(w, r, err)

			return
		}
	}
	slog.InfoContext(ctx, "ai added", "provider", ai.Provider, "model", ai.Model)
	s.settings(w, r, domain.User{})
}

// activateAI switches the agent to an AI the admin added ({"id"}), once it answers.
func (s *server) activateAI(w http.ResponseWriter, r *http.Request, _ domain.User) {
	var in struct {
		ID int64 `json:"id"`
	}
	if !decode(w, r, &in) {
		return
	}
	ctx := r.Context()
	id := in.ID
	ais, err := s.Settings.AIs(ctx)
	if err != nil {
		internal(w, r, err)

		return
	}
	i := slices.IndexFunc(ais.List, func(a domain.AI) bool { return a.ID == id })
	if i < 0 {
		fail(w, http.StatusNotFound, "no such AI")

		return
	}
	ai := ais.List[i]
	if err := s.CheckAI(ctx, ai); err != nil {
		slog.WarnContext(ctx, "ai check failed", "provider", ai.Provider, "model", ai.Model, "error", err.Error())
		fail(w, http.StatusUnprocessableEntity, err.Error())

		return
	}
	if err := s.Settings.ActivateAI(ctx, id); err != nil {
		failErr(w, err)

		return
	}
	if err := s.UseAI(ai); err != nil {
		internal(w, r, err)

		return
	}
	slog.InfoContext(ctx, "ai activated", "provider", ai.Provider, "model", ai.Model)
	s.settings(w, r, domain.User{})
}

func (s *server) removeAI(w http.ResponseWriter, r *http.Request, _ domain.User) {
	id, _ := strconv.ParseInt(r.PathValue("id"), 10, 64)
	err := s.Settings.RemoveAI(r.Context(), id)
	if errors.Is(err, service.ErrActiveAI) {
		fail(w, http.StatusConflict, err.Error())

		return
	}
	if err != nil {
		failErr(w, err)

		return
	}
	slog.InfoContext(r.Context(), "ai removed")
	s.settings(w, r, domain.User{})
}

// setTelegram checks a bot token, keeps it and (re)starts the bot with it.
func (s *server) setTelegram(w http.ResponseWriter, r *http.Request, _ domain.User) {
	var in struct {
		Token string `json:"token"`
	}
	if !decode(w, r, &in) {
		return
	}
	ctx := r.Context()
	token := strings.TrimSpace(in.Token)
	if token == "" {
		fail(w, http.StatusUnprocessableEntity, "the token is required")

		return
	}
	username, err := s.UseTelegram(ctx, token)
	if err != nil {
		slog.WarnContext(ctx, "telegram token refused", "error", err.Error())
		fail(w, http.StatusUnprocessableEntity, err.Error())

		return
	}
	if err := s.Settings.SetTelegram(ctx, domain.TelegramBot{Token: token, Username: username}); err != nil {
		internal(w, r, err)

		return
	}
	slog.InfoContext(ctx, "telegram token set")
	s.settings(w, r, domain.User{})
}

// switchTelegram turns the bot on (checking the saved token again) or off; the token stays.
func (s *server) switchTelegram(w http.ResponseWriter, r *http.Request, _ domain.User) {
	var in struct {
		Enabled bool `json:"enabled"`
	}
	if !decode(w, r, &in) {
		return
	}
	ctx := r.Context()
	bot, err := s.Settings.Telegram(ctx)
	if err != nil {
		internal(w, r, err)

		return
	}
	if bot.Token == "" {
		fail(w, http.StatusConflict, "no bot token is saved")

		return
	}
	token := ""
	if in.Enabled {
		token = bot.Token
	}
	if _, err := s.UseTelegram(ctx, token); err != nil {
		slog.WarnContext(ctx, "telegram token refused", "error", err.Error())
		fail(w, http.StatusUnprocessableEntity, err.Error())

		return
	}
	bot.Off = !in.Enabled
	if err := s.Settings.SetTelegram(ctx, bot); err != nil {
		internal(w, r, err)

		return
	}
	slog.InfoContext(ctx, "telegram switched", "on", in.Enabled)
	s.settings(w, r, domain.User{})
}
