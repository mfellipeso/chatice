// Package telegram is the Telegram channel: it long-polls the Bot API, hands messages to the
// chat API and sends the replies. A sender is identified by sharing their own phone once (a
// contact button), which links their Telegram account to the household user owning that phone.
package telegram

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"

	"chatice/src/internal/chat"
	"chatice/src/internal/domain"
	"chatice/src/internal/i18n"
	"chatice/src/internal/service"
)

// pollSeconds is the long-poll wait; the HTTP timeout is a bit longer, so a dead connection
// cannot hang the bot.
const pollSeconds = 50

type Bot struct {
	token    string
	api      string
	http     *http.Client
	chat     *chat.Service
	accounts *service.Accounts
	// locale of the fixed texts sent to strangers.
	locale string
}

func New(token string, c *chat.Service, accounts *service.Accounts, defaultLocale string) *Bot {
	return &Bot{token: token, api: "https://api.telegram.org", http: &http.Client{Timeout: (pollSeconds + 10) * time.Second},
		chat: c, accounts: accounts, locale: defaultLocale}
}

type message struct {
	Chat struct {
		ID   int64  `json:"id"`
		Type string `json:"type"`
	} `json:"chat"`
	From *struct {
		ID    int64 `json:"id"`
		IsBot bool  `json:"is_bot"`
	} `json:"from"`
	Text    string `json:"text"`
	Caption string `json:"caption"`
	// Photo is the same photo in several sizes, smallest first.
	Photo []struct {
		FileID string `json:"file_id"`
	} `json:"photo"`
	Contact *struct {
		PhoneNumber string `json:"phone_number"`
		UserID      int64  `json:"user_id"`
	} `json:"contact"`
}

// photoID is the file id of the largest size of the message's photo; "" when none.
func (m message) photoID() string {
	if len(m.Photo) == 0 {
		return ""
	}

	return m.Photo[len(m.Photo)-1].FileID
}

// outgoing is a sendMessage body.
type outgoing struct {
	ChatID      any    `json:"chat_id"`
	Text        string `json:"text"`
	ParseMode   string `json:"parse_mode,omitempty"`
	ReplyMarkup any    `json:"reply_markup,omitempty"`
}

var bold = regexp.MustCompile(`\*(\S[^*\n]*?)\*`)

// html turns the agent's chat style (*bold*) into Telegram HTML, everything else escaped.
func html(text string) string {
	escaped := strings.NewReplacer("&", "&amp;", "<", "&lt;", ">", "&gt;").Replace(text)

	return bold.ReplaceAllString(escaped, "<b>$1</b>")
}

// answer is the reply to m; false when nothing should be sent. image is the downloaded photo.
func (b *Bot) answer(ctx context.Context, m message, image []byte) (outgoing, bool) {
	if m.From == nil {
		return outgoing{}, false
	}
	account := strconv.FormatInt(m.From.ID, 10)
	private := m.Chat.Type == "private"
	if c := m.Contact; c != nil {
		// Only the sender's own card, and only in private chats: codes never go to groups.
		if c.UserID != m.From.ID || !private {
			return outgoing{}, false
		}

		return b.shared(ctx, m.Chat.ID, c.PhoneNumber, account), true
	}
	if m.photoID() != "" && image == nil {
		return outgoing{}, false // the download failed and was logged
	}
	text := m.Text
	if text == "" {
		text = m.Caption
	}
	reply, ok := b.chat.Respond(ctx, domain.Telegram, chat.Message{Chat: strconv.FormatInt(m.Chat.ID, 10), From: account,
		Group: !private, FromBot: m.From.IsBot, Text: text, Image: image})
	switch {
	case !ok:
		return outgoing{}, false
	case !reply.Unregistered:
		return outgoing{ChatID: m.Chat.ID, Text: html(reply.Text), ParseMode: "HTML"}, true
	case !private: // the contact button works in private chats only
		return outgoing{ChatID: m.Chat.ID, Text: i18n.T(b.locale, "telegram.unregistered_group")}, true
	}
	button := map[string]any{"text": i18n.T(b.locale, "telegram.share_button"), "request_contact": true}

	return outgoing{ChatID: m.Chat.ID, Text: i18n.T(b.locale, "telegram.share_phone"),
		ReplyMarkup: map[string]any{"keyboard": [][]any{{button}}, "resize_keyboard": true, "one_time_keyboard": true}}, true
}

// shared remembers the phone an account shared; the code to confirm it comes from the profile.
func (b *Bot) shared(ctx context.Context, chatID int64, phone, account string) outgoing {
	done := map[string]bool{"remove_keyboard": true}
	u, err := b.accounts.ShareChat(ctx, domain.Telegram, phone, account)
	slog.InfoContext(ctx, "telegram phone shared", "linked", err == nil)
	switch {
	case err == nil:
		return outgoing{ChatID: chatID, Text: i18n.T(u.Locale, "telegram.linked", "{name}", u.DisplayName), ReplyMarkup: done}
	case !errors.Is(err, domain.ErrNotFound):
		slog.ErrorContext(ctx, "telegram phone share failed", "error", err.Error())
	}

	return outgoing{ChatID: chatID, Text: i18n.T(b.locale, "telegram.shared"), ReplyMarkup: done}
}

// call runs a Bot API method. The token is in every URL, so errors never carry the URL.
func (b *Bot) call(ctx context.Context, method string, body, result any) error {
	payload, err := json.Marshal(body)
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, b.api+"/bot"+b.token+"/"+method, bytes.NewReader(payload))
	if err != nil {
		return errors.New("bad telegram request")
	}
	req.Header.Set("Content-Type", "application/json")
	res, err := b.http.Do(req)
	if err != nil {
		return hideURL(err)
	}
	defer res.Body.Close()
	var reply struct {
		OK          bool            `json:"ok"`
		Result      json.RawMessage `json:"result"`
		Description string          `json:"description"`
	}
	if err := json.NewDecoder(res.Body).Decode(&reply); err != nil {
		return fmt.Errorf("telegram bad reply: %w", err)
	}
	if !reply.OK {
		return fmt.Errorf("telegram error: %s", reply.Description)
	}
	if result == nil {
		return nil
	}

	return json.Unmarshal(reply.Result, result)
}

func hideURL(err error) error {
	var u *url.Error
	if errors.As(err, &u) {
		return fmt.Errorf("telegram %s: %w", u.Op, u.Err)
	}

	return err
}

// maxPhoto bounds a download; photos sent to bots are a few hundred KB.
const maxPhoto = 20 << 20

func (b *Bot) download(ctx context.Context, fileID string) ([]byte, error) {
	var file struct {
		FilePath string `json:"file_path"`
	}
	if err := b.call(ctx, "getFile", map[string]string{"file_id": fileID}, &file); err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, b.api+"/file/bot"+b.token+"/"+file.FilePath, nil)
	if err != nil {
		return nil, errors.New("bad telegram file path")
	}
	res, err := b.http.Do(req)
	if err != nil {
		return nil, hideURL(err)
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("telegram file download returned %s", res.Status)
	}

	return io.ReadAll(io.LimitReader(res.Body, maxPhoto))
}

// Send delivers a text outside a conversation (a confirmation code) to an account's private chat.
func (b *Bot) Send(ctx context.Context, to, text string) error {
	return b.call(ctx, "sendMessage", outgoing{ChatID: to, Text: text}, nil)
}

// Run long-polls updates until ctx ends; a failed poll is retried after a pause. Each message
// runs on its own, so the next poll confirms it to Telegram right away (no replay after a restart).
func (b *Bot) Run(ctx context.Context) {
	slog.InfoContext(ctx, "telegram polling")
	offset := int64(0)
	for ctx.Err() == nil {
		var updates []struct {
			UpdateID int64    `json:"update_id"`
			Message  *message `json:"message"`
		}
		poll := map[string]any{"offset": offset, "timeout": pollSeconds, "allowed_updates": []string{"message"}}
		if err := b.call(ctx, "getUpdates", poll, &updates); err != nil {
			if ctx.Err() == nil {
				slog.WarnContext(ctx, "telegram poll failed", "error", err.Error())
				sleep(ctx, 5*time.Second)
			}

			continue
		}
		for _, u := range updates {
			offset = u.UpdateID + 1
			if u.Message != nil {
				go b.handle(ctx, *u.Message)
			}
		}
	}
}

func (b *Bot) handle(ctx context.Context, m message) {
	var image []byte
	if id := m.photoID(); id != "" {
		var err error
		if image, err = b.download(ctx, id); err != nil {
			slog.WarnContext(ctx, "telegram photo download failed", "error", err.Error())
		}
	}
	reply, ok := b.answer(ctx, m, image)
	if !ok {
		return
	}
	// ponytail: no 4096-char split or 429 retry; replies are short and traffic is one household.
	if err := b.call(ctx, "sendMessage", reply, nil); err != nil {
		slog.ErrorContext(ctx, "telegram send failed", "error", err.Error())
	}
}

func sleep(ctx context.Context, d time.Duration) {
	select {
	case <-ctx.Done():
	case <-time.After(d):
	}
}
