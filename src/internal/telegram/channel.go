package telegram

import (
	"context"
	"log/slog"
	"sync"

	"chatice/src/internal/chat"
	"chatice/src/internal/domain"
	"chatice/src/internal/service"
)

// Channel keeps the bot running with the token the admin set: Use checks a new token and
// restarts the bot with it.
type Channel struct {
	// base is the app's lifetime: a bot runs until it ends or the token changes.
	base     context.Context
	chat     *chat.Service
	accounts *service.Accounts
	locale   string
	api      string

	mu   sync.Mutex
	stop context.CancelFunc
}

func NewChannel(base context.Context, c *chat.Service, accounts *service.Accounts, defaultLocale string) *Channel {
	return &Channel{base: base, chat: c, accounts: accounts, locale: defaultLocale, api: "https://api.telegram.org"}
}

// Start runs the bot with token, stopping the one before; blank only stops it.
func (ch *Channel) Start(token string) {
	ch.mu.Lock()
	defer ch.mu.Unlock()
	if ch.stop != nil {
		ch.stop()
		ch.stop = nil
		ch.chat.Register(domain.Telegram, nil)
		slog.InfoContext(ch.base, "telegram stopped")
	}
	if token == "" {
		return
	}
	b := ch.bot(token)
	run, stop := context.WithCancel(ch.base)
	ch.stop = stop
	ch.chat.Register(domain.Telegram, b)
	go b.Run(run)
}

func (ch *Channel) bot(token string) *Bot {
	b := New(token, ch.chat, ch.accounts, ch.locale)
	b.api = ch.api

	return b
}

// Use checks token with the Bot API, then runs the bot with it and returns its username.
// Blank stops the bot.
func (ch *Channel) Use(ctx context.Context, token string) (string, error) {
	if token == "" {
		ch.Start("")

		return "", nil
	}
	var me struct {
		Username string `json:"username"`
	}
	if err := ch.bot(token).call(ctx, "getMe", struct{}{}, &me); err != nil {
		return "", err
	}
	ch.Start(token)

	return me.Username, nil
}
