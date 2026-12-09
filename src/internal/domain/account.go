package domain

import (
	"errors"
	"strings"
)

var (
	ErrNotFound       = errors.New("not found")
	ErrBadCredentials = errors.New("wrong username or password")
	ErrTaken          = errors.New("the username is taken")
	// ErrNotEnough: taking out more than a piggy bank holds.
	ErrNotEnough = errors.New("not enough saved")
)

// User is a household member: the same identity on the web, MCP and the chat channels.
type User struct {
	ID       int64  `json:"id"`
	Username string `json:"username"`
	// DisplayName is how the bot addresses the user; also the person on their expenses.
	DisplayName string  `json:"display_name"`
	Locale      string  `json:"locale"`
	Pronouns    *string `json:"pronouns"`
	// Admin manages the members and the app's settings.
	Admin bool `json:"admin"`
}

type NewUser struct {
	Username    string `json:"username"`
	DisplayName string `json:"display_name"`
	Locale      string `json:"locale"`
	// Pronouns are one of Pronouns, or blank.
	Pronouns string `json:"pronouns"`
}

// Pronouns are the codes a user may pick; labelled in the locales as pronouns.<code>.
var Pronouns = []string{"he", "she", "they", "any"}

// Locales the app speaks.
var Locales = []string{"en", "pt-BR"}

// Chat channels a user can link a phone to. A new channel (e.g. WhatsApp) is one more name.
const Telegram = "telegram"

var Channels = []string{Telegram}

// Contact is a user's phone on one chat channel.
type Contact struct {
	Channel  string `json:"channel"`
	Phone    string `json:"phone"`
	Verified bool   `json:"verified"`
	// Pending: a code went out and can still be typed.
	Pending bool `json:"pending"`
}

// NormalizePhone keeps digits only, adding Brazil's country code when the number is just DDD +
// phone (10 or 11 digits), as Brazilians usually type it, and the 9th digit of Brazilian mobiles.
func NormalizePhone(raw string) string {
	var b strings.Builder
	for _, r := range raw {
		if r >= '0' && r <= '9' {
			b.WriteRune(r)
		}
	}
	digits := b.String()
	if !strings.HasPrefix(strings.TrimSpace(raw), "+") && (len(digits) == 10 || len(digits) == 11) {
		digits = "55" + digits
	}
	if len(digits) == 12 && strings.HasPrefix(digits, "55") && strings.ContainsRune("6789", rune(digits[4])) {
		digits = digits[:4] + "9" + digits[4:]
	}

	return digits
}

// PhoneKey is the matching form of a normalized phone: Brazilian mobiles without the 9th digit,
// which older WhatsApp addresses omit.
func PhoneKey(digits string) string {
	if len(digits) == 13 && strings.HasPrefix(digits, "55") && digits[4] == '9' {
		return digits[:4] + digits[5:]
	}

	return digits
}
