package service

import (
	"context"
	"encoding/json"
	"errors"
	"slices"

	"chatice/src/internal/crypto"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
)

// Settings are what the admin configures in the app instead of the environment: the AI and the
// Telegram bot token. Every value is sealed, keys and tokens included.
type Settings struct {
	repo *repository.Settings
}

func NewSettings(repo *repository.Settings) *Settings { return &Settings{repo: repo} }

// ErrActiveAI: the AI the agent uses cannot be removed; mark another one first.
var ErrActiveAI = errors.New("the active AI cannot be removed")

const (
	aiSetting       = "ais"
	telegramSetting = "telegram"
)

// get is the unsealed value; "" when unset.
func (s *Settings) get(ctx context.Context, name string) (string, error) {
	sealed, err := s.repo.Get(ctx, name)
	if errors.Is(err, domain.ErrNotFound) {
		return "", nil
	}
	if err != nil {
		return "", err
	}

	return crypto.Unseal(sealed)
}

// put seals and stores value; "" removes it.
func (s *Settings) put(ctx context.Context, name, value string) error {
	if value == "" {
		return s.repo.Delete(ctx, name)
	}

	return s.repo.Put(ctx, name, crypto.Seal(value))
}

func (s *Settings) getJSON(ctx context.Context, name string, v any) error {
	raw, err := s.get(ctx, name)
	if err != nil || raw == "" {
		return err
	}

	return json.Unmarshal([]byte(raw), v)
}

func (s *Settings) putJSON(ctx context.Context, name string, v any) error {
	raw, err := json.Marshal(v)
	if err != nil {
		return err
	}

	return s.put(ctx, name, string(raw))
}

// AIs are the AI services the admin added.
func (s *Settings) AIs(ctx context.Context) (domain.AIs, error) {
	var ais domain.AIs

	return ais, s.getJSON(ctx, aiSetting, &ais)
}

// AddAI keeps ai under a new id; the first one added becomes the active one.
func (s *Settings) AddAI(ctx context.Context, ai domain.AI) (domain.AI, error) {
	ais, err := s.AIs(ctx)
	if err != nil {
		return ai, err
	}
	ai.ID = 1
	for _, a := range ais.List {
		ai.ID = max(ai.ID, a.ID+1)
	}
	ais.List = append(ais.List, ai)
	if len(ais.List) == 1 {
		ais.Active = ai.ID
	}

	return ai, s.putJSON(ctx, aiSetting, ais)
}

// ActivateAI makes id the AI the agent uses; ErrNotFound when there is no such AI.
func (s *Settings) ActivateAI(ctx context.Context, id int64) error {
	ais, err := s.AIs(ctx)
	if err != nil {
		return err
	}
	if !slices.ContainsFunc(ais.List, func(a domain.AI) bool { return a.ID == id }) {
		return domain.ErrNotFound
	}
	ais.Active = id

	return s.putJSON(ctx, aiSetting, ais)
}

// RemoveAI deletes an AI; ErrActiveAI for the one in use.
func (s *Settings) RemoveAI(ctx context.Context, id int64) error {
	ais, err := s.AIs(ctx)
	if err != nil {
		return err
	}
	if id == ais.Active {
		return ErrActiveAI
	}
	n := len(ais.List)
	ais.List = slices.DeleteFunc(ais.List, func(a domain.AI) bool { return a.ID == id })
	if len(ais.List) == n {
		return domain.ErrNotFound
	}

	return s.putJSON(ctx, aiSetting, ais)
}

// Telegram is the connected bot; zero when none is.
func (s *Settings) Telegram(ctx context.Context) (domain.TelegramBot, error) {
	var bot domain.TelegramBot

	return bot, s.getJSON(ctx, telegramSetting, &bot)
}

func (s *Settings) SetTelegram(ctx context.Context, bot domain.TelegramBot) error {
	return s.putJSON(ctx, telegramSetting, bot)
}

// Hint is the end of a secret, enough to tell which one is saved: its last 4 characters, and
// nothing for short ones.
func Hint(secret string) string {
	r := []rune(secret)
	if len(r) < 16 {
		return ""
	}

	return string(r[len(r)-4:])
}
