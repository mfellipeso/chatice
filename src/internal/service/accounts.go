package service

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"unicode/utf8"

	"chatice/src/internal/crypto"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
)

// MaxCodeAttempts are the wrong tries before a code is void and a new one must be sent.
const MaxCodeAttempts = 5

// MinPassword is the shortest password accepted.
const MinPassword = 8

var (
	// ErrCodeNotIssued: the contact is confirmed already, missing, or a code went out under a minute ago.
	ErrCodeNotIssued = errors.New("no code issued")
	ErrShortPassword = fmt.Errorf("the password needs at least %d characters", MinPassword)
	// ErrSetupDone: the app has its admin already.
	ErrSetupDone = errors.New("the app is set up already")
)

// Accounts is users, browser sessions and the phones that identify chat senders.
type Accounts struct {
	repo *repository.Accounts
}

func NewAccounts(repo *repository.Accounts) *Accounts { return &Accounts{repo: repo} }

func validName(name string) (string, error) {
	if name = strings.TrimSpace(name); name == "" {
		return "", errors.New("the name is required")
	}

	return name, nil
}

func validLocale(locale string) error {
	if !slices.Contains(domain.Locales, locale) {
		return fmt.Errorf("unsupported locale: %s", locale)
	}

	return nil
}

func validNewUser(u domain.NewUser) (domain.NewUser, error) {
	name, err := validName(u.DisplayName)
	if err != nil {
		return u, err
	}
	if err := validLocale(u.Locale); err != nil {
		return u, err
	}
	if u.Pronouns = strings.TrimSpace(u.Pronouns); u.Pronouns != "" && !slices.Contains(domain.Pronouns, u.Pronouns) {
		return u, fmt.Errorf("unknown pronouns: %s", u.Pronouns)
	}
	u.DisplayName, u.Username = name, strings.TrimSpace(u.Username)
	if u.Username == "" || strings.Trim(u.Username, "abcdefghijklmnopqrstuvwxyz0123456789._-") != "" {
		return u, errors.New("the username takes lowercase letters, digits, dots, dashes and underscores")
	}

	return u, nil
}

func validPassword(password string) error {
	if utf8.RuneCountInString(password) < MinPassword {
		return ErrShortPassword
	}

	return nil
}

func (a *Accounts) CreateUser(ctx context.Context, u domain.NewUser) (domain.User, error) {
	u, err := validNewUser(u)
	if err != nil {
		return domain.User{}, err
	}

	return a.repo.CreateUser(ctx, u)
}

// NeedsSetup: no admin yet, so the first visit makes one.
func (a *Accounts) NeedsSetup(ctx context.Context) (bool, error) {
	ok, err := a.repo.HasAdmin(ctx)

	return !ok, err
}

// Setup makes the first admin with its password; ErrSetupDone once there is one.
func (a *Accounts) Setup(ctx context.Context, u domain.NewUser, password string) (domain.User, error) {
	u, err := validNewUser(u)
	if err != nil {
		return domain.User{}, err
	}
	if err := validPassword(password); err != nil {
		return domain.User{}, err
	}
	admin, err := a.repo.CreateFirstAdmin(ctx, u, crypto.HashPassword(password))
	if errors.Is(err, domain.ErrNotFound) {
		return admin, ErrSetupDone
	}

	return admin, err
}

func (a *Accounts) User(ctx context.Context, id int64) (domain.User, error) {
	return a.repo.User(ctx, id)
}

func (a *Accounts) Users(ctx context.Context) ([]domain.User, error) { return a.repo.Users(ctx) }

func (a *Accounts) UpdateProfile(ctx context.Context, id int64, displayName, locale string) (domain.User, error) {
	name, err := validName(displayName)
	if err != nil {
		return domain.User{}, err
	}
	if err := validLocale(locale); err != nil {
		return domain.User{}, err
	}
	if err := a.repo.UpdateProfile(ctx, id, name, locale); err != nil {
		return domain.User{}, err
	}

	return a.repo.User(ctx, id)
}

// SetPronouns sets one of domain.Pronouns; blank clears them.
func (a *Accounts) SetPronouns(ctx context.Context, id int64, code string) error {
	if code = strings.TrimSpace(code); code == "" {
		return a.repo.SetPronouns(ctx, id, nil)
	}
	if !slices.Contains(domain.Pronouns, code) {
		return fmt.Errorf("unknown pronouns: %s", code)
	}

	return a.repo.SetPronouns(ctx, id, &code)
}

func (a *Accounts) SetPassword(ctx context.Context, id int64, password string) error {
	if err := validPassword(password); err != nil {
		return err
	}

	return a.repo.SetPassword(ctx, id, crypto.HashPassword(password))
}

// ChangePassword sets a new password and ends every other session of the user.
func (a *Accounts) ChangePassword(ctx context.Context, id int64, password, keepToken string) error {
	if err := a.SetPassword(ctx, id, password); err != nil {
		return err
	}

	return a.repo.DeleteOtherSessions(ctx, id, crypto.SHA256Hex(keepToken))
}

// Authenticate checks a username and password; unknown users cost the same time as wrong passwords.
func (a *Accounts) Authenticate(ctx context.Context, username, password string) (domain.User, error) {
	u, hash, err := a.repo.Credentials(ctx, username)
	if errors.Is(err, domain.ErrNotFound) {
		crypto.VerifyDummy(password)

		return domain.User{}, domain.ErrBadCredentials
	}
	if err != nil {
		return domain.User{}, err
	}
	if !crypto.VerifyPassword(password, hash) {
		return domain.User{}, domain.ErrBadCredentials
	}

	return u, nil
}

// DeleteUser removes the user and everything private to them (private chats with the agent,
// private memory and notes included); household records stay.
func (a *Accounts) DeleteUser(ctx context.Context, id int64) error {
	return a.repo.DeleteUser(ctx, id, crypto.MAC(UserScope(id)))
}

// StartSession opens a session for hours and returns the opaque token for the cookie.
func (a *Accounts) StartSession(ctx context.Context, userID int64, hours int) (string, error) {
	token := crypto.RandomToken()

	return token, a.repo.CreateSession(ctx, crypto.SHA256Hex(token), userID, hours)
}

// SessionUser is the user of a live session; ErrNotFound for a dead one.
func (a *Accounts) SessionUser(ctx context.Context, token string) (domain.User, error) {
	return a.repo.SessionUser(ctx, crypto.SHA256Hex(token))
}

func (a *Accounts) EndSession(ctx context.Context, token string) error {
	return a.repo.DeleteSession(ctx, crypto.SHA256Hex(token))
}

// Contacts: phones are sealed where they are read back and kept as keyed hashes where they are
// looked up; chat accounts and codes only as keyed hashes (plus the sealed address to send to).

func phoneKey(phone string) string { return crypto.MAC(domain.PhoneKey(domain.NormalizePhone(phone))) }

func validChannel(channel string) error {
	if !slices.Contains(domain.Channels, channel) {
		return fmt.Errorf("unknown channel: %s", channel)
	}

	return nil
}

func (a *Accounts) Contacts(ctx context.Context, userID int64) ([]domain.Contact, error) {
	stored, err := a.repo.Contacts(ctx, userID)
	if err != nil {
		return nil, err
	}
	contacts := []domain.Contact{}
	for _, c := range stored {
		phone, err := crypto.Unseal(c.Phone)
		if err != nil {
			return nil, err
		}
		contacts = append(contacts, domain.Contact{Channel: c.Channel, Phone: phone, Verified: c.Verified, Pending: c.Pending})
	}

	return contacts, nil
}

// SetPhone saves the user's phone on channel (blank removes it); a new phone starts unverified.
// It reports whether the phone changed.
func (a *Accounts) SetPhone(ctx context.Context, userID int64, channel, raw string) (bool, error) {
	if err := validChannel(channel); err != nil {
		return false, err
	}
	raw = strings.TrimSpace(raw)
	phone := domain.NormalizePhone(raw)
	if raw != "" && phone == "" {
		return false, fmt.Errorf("invalid phone: %s", raw)
	}
	current, err := a.repo.PhoneKey(ctx, userID, channel)
	if err != nil {
		return false, err
	}
	if phone == "" {
		return current != "", a.repo.RemoveContact(ctx, userID, channel)
	}
	key := phoneKey(phone)
	if key == current {
		return false, nil
	}

	return true, a.repo.SetContact(ctx, userID, channel, crypto.Seal(phone), key)
}

// IssueCode is a fresh 6-digit code for the user's unconfirmed contact, valid for 15 minutes.
func (a *Accounts) IssueCode(ctx context.Context, userID int64, channel string) (string, error) {
	code := crypto.RandomCode()
	ok, err := a.repo.StoreCode(ctx, userID, channel, crypto.MAC(code))
	if err != nil {
		return "", err
	}
	if !ok {
		return "", ErrCodeNotIssued
	}

	return code, nil
}

// ConfirmCode verifies the contact when code matches the pending one.
func (a *Accounts) ConfirmCode(ctx context.Context, userID int64, channel, code string) (bool, error) {
	return a.repo.Confirm(ctx, userID, channel, crypto.MAC(strings.TrimSpace(code)), MaxCodeAttempts)
}

// Sender is the user behind a chat account (its id on the channel); ErrNotFound when unverified.
func (a *Accounts) Sender(ctx context.Context, channel, chat string) (domain.User, error) {
	return a.repo.UserByChat(ctx, channel, crypto.MAC(chat))
}

// ShareChat remembers that a chat account shared phone with the bot and returns the user already
// linked to that account (ErrNotFound when none).
func (a *Accounts) ShareChat(ctx context.Context, channel, phone, chat string) (domain.User, error) {
	if err := a.repo.Share(ctx, channel, phoneKey(phone), crypto.MAC(chat), crypto.Seal(chat)); err != nil {
		return domain.User{}, err
	}

	return a.Sender(ctx, channel, chat)
}

// LinkedChat ties the user's contact to the chat account that shared its phone and returns
// that account, where the code goes; ErrNotFound until the phone was shared with the bot.
func (a *Accounts) LinkedChat(ctx context.Context, userID int64, channel string) (string, error) {
	sealed, err := a.repo.LinkShare(ctx, userID, channel)
	if err != nil {
		return "", err
	}

	return crypto.Unseal(sealed)
}
