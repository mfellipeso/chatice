// Package chat is the API every chat channel goes through. A channel (Telegram today, maybe
// WhatsApp later) only carries messages: it reports each one as a Message, sends back the
// Reply that Respond decides and delivers confirmation codes as a Sender. Who the sender is,
// whether to answer and what to say live here and in the agent, never in a channel.
package chat

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"strings"
	"sync"

	"chatice/src/internal/agent"
	"chatice/src/internal/domain"
	"chatice/src/internal/i18n"
	"chatice/src/internal/service"
)

// Handler answers a household member: the agent.
type Handler interface {
	Handle(ctx context.Context, r agent.Request) (agent.Turn, error)
}

// Sender delivers a text outside a conversation (a confirmation code) to an account on its channel.
type Sender interface {
	Send(ctx context.Context, to, text string) error
}

// Message is an incoming message as a channel reports it.
type Message struct {
	// Chat is the conversation's id on the channel: a group, or a private chat.
	Chat string
	// From is the sender's account id on the channel.
	From  string
	Group bool
	// FromBot: sent by a bot, this one included. Bots are never answered.
	FromBot bool
	Text    string
	// Image is a photo sent with the message; Text is its caption.
	Image []byte
}

// Reply is what a channel sends back. Unregistered: the sender is not a household member, and
// the channel sends its own fixed text (how to link an account there), never the LLM's.
type Reply struct {
	Text         string
	Unregistered bool
}

// ErrChannelOff: no sender is registered for the channel (e.g. no bot token).
var ErrChannelOff = errors.New("the channel is off")

type Service struct {
	handler  Handler
	accounts *service.Accounts
	allowed  []string
	// senders change at runtime, when the admin sets a channel's token.
	mu      sync.RWMutex
	senders map[string]Sender
}

// New is the chat API; allowed are the group chats it answers in (private chats always are).
func New(h Handler, accounts *service.Accounts, allowed []string) *Service {
	return &Service{handler: h, accounts: accounts, allowed: allowed, senders: map[string]Sender{}}
}

// Register makes a running channel able to send confirmation codes; nil turns it off.
func (s *Service) Register(channel string, sender Sender) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if sender == nil {
		delete(s.senders, channel)

		return
	}
	s.senders[channel] = sender
}

func (s *Service) sender(channel string) Sender {
	s.mu.RLock()
	defer s.mu.RUnlock()

	return s.senders[channel]
}

// On reports whether the channel is running.
func (s *Service) On(channel string) bool { return s.sender(channel) != nil }

// Respond decides what to answer m from channel; false when nothing should be sent.
func (s *Service) Respond(ctx context.Context, channel string, m Message) (Reply, bool) {
	text := strings.TrimSpace(m.Text)
	if m.FromBot || text == "" && m.Image == nil {
		return Reply{}, false
	}
	if m.Group && !slices.Contains(s.allowed, m.Chat) {
		// A group's id (no person's) is logged so it can be added to ALLOWED_CHATS.
		slog.InfoContext(ctx, "ignored message from a group not in ALLOWED_CHATS", "channel", channel, "chat", m.Chat)

		return Reply{}, false
	}
	user, err := s.accounts.Sender(ctx, channel, m.From)
	if errors.Is(err, domain.ErrNotFound) {
		slog.InfoContext(ctx, "unregistered sender", "channel", channel)

		return Reply{Unregistered: true}, true
	}
	if err != nil {
		slog.ErrorContext(ctx, "sender lookup failed", "channel", channel, "error", err.Error())

		return Reply{}, false
	}
	turn, err := s.handler.Handle(ctx, agent.Request{Chat: m.Chat, Group: m.Group, Sender: user, Text: text, Image: m.Image})
	if errors.Is(err, agent.ErrNoModel) {
		return Reply{Text: i18n.T(user.Locale, "chat.no_ai")}, true
	}
	if err != nil {
		return Reply{}, false // the agent logged it
	}

	return Reply{Text: turn.Reply}, true
}

// SendCode issues a confirmation code for the user's phone on channel and sends it to the
// account that shared that phone with the bot. domain.ErrNotFound until the phone was shared;
// service.ErrCodeNotIssued when confirmed already or a code went out under a minute ago.
func (s *Service) SendCode(ctx context.Context, u domain.User, channel string) error {
	sender := s.sender(channel)
	if sender == nil {
		return ErrChannelOff
	}
	to, err := s.accounts.LinkedChat(ctx, u.ID, channel)
	if err != nil {
		return err
	}
	code, err := s.accounts.IssueCode(ctx, u.ID, channel)
	if err != nil {
		return err
	}
	slog.InfoContext(ctx, "phone code issued", "user", u.ID, "channel", channel)
	if err := sender.Send(ctx, to, i18n.T(u.Locale, "code.message", "{user}", u.Username, "{code}", code)); err != nil {
		return fmt.Errorf("code not sent: %w", err)
	}

	return nil
}
