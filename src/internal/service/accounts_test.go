package service_test

import (
	"context"
	"database/sql"
	"errors"
	"strings"
	"testing"

	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func init() { crypto.SetKey("test key") }

type accountsKit struct {
	t   *testing.T
	ctx context.Context
	db  *sql.DB
	*service.Accounts
}

func newAccounts(t *testing.T) accountsKit {
	t.Helper()
	db, err := database.Open(context.Background(), ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })

	return accountsKit{t, context.Background(), db, service.NewAccounts(repository.NewAccounts(db))}
}

func (k accountsKit) user(username, name string) domain.User {
	k.t.Helper()
	u, err := k.CreateUser(k.ctx, domain.NewUser{Username: username, DisplayName: name, Locale: "pt-BR"})
	if err != nil {
		k.t.Fatal(err)
	}

	return u
}

func (k accountsKit) exec(query string) {
	k.t.Helper()
	if _, err := k.db.Exec(query); err != nil {
		k.t.Fatal(err)
	}
}

func (k accountsKit) code(id int64) string {
	k.t.Helper()
	code, err := k.IssueCode(k.ctx, id, domain.Telegram)
	if err != nil {
		k.t.Fatal(err)
	}

	return code
}

func (k accountsKit) confirm(id int64, code string) bool {
	k.t.Helper()
	ok, err := k.ConfirmCode(k.ctx, id, domain.Telegram, code)
	if err != nil {
		k.t.Fatal(err)
	}

	return ok
}

func (k accountsKit) setPhone(id int64, phone string) bool {
	k.t.Helper()
	changed, err := k.SetPhone(k.ctx, id, domain.Telegram, phone)
	if err != nil {
		k.t.Fatal(err)
	}

	return changed
}

func (k accountsKit) sender(chat string) (int64, error) {
	u, err := k.Sender(k.ctx, domain.Telegram, chat)

	return u.ID, err
}

func wrongCode(code string) string {
	if code == "000000" {
		return "111111"
	}

	return "000000"
}

// Users

func TestUsernamesAreUniqueAndNamesRequired(t *testing.T) {
	k := newAccounts(t)
	k.user("ana", "Ana")
	if _, err := k.CreateUser(k.ctx, domain.NewUser{Username: "ana", DisplayName: "Ana", Locale: "pt-BR"}); !errors.Is(err, domain.ErrTaken) {
		t.Fatal("duplicate username")
	}
	if _, err := k.CreateUser(k.ctx, domain.NewUser{Username: "bob", DisplayName: " ", Locale: "pt-BR"}); err == nil {
		t.Fatal("blank name")
	}
	if _, err := k.CreateUser(k.ctx, domain.NewUser{Username: "bob", DisplayName: "Bob", Locale: "fr"}); err == nil {
		t.Fatal("unsupported locale")
	}
	for _, bad := range []string{"Bob", "bob smith", "bób"} {
		if _, err := k.CreateUser(k.ctx, domain.NewUser{Username: bad, DisplayName: "Bob", Locale: "en"}); err == nil {
			t.Error("username accepted:", bad)
		}
	}
}

func TestSetupMakesTheFirstAdminOnlyOnce(t *testing.T) {
	k := newAccounts(t)
	k.user("ana", "Ana") // a member is no admin: setup is still needed
	if needed, err := k.NeedsSetup(k.ctx); err != nil || !needed {
		t.Fatal(needed, err)
	}
	if _, err := k.Setup(k.ctx, domain.NewUser{Username: "root", DisplayName: "Root", Locale: "en"}, "short"); !errors.Is(err, service.ErrShortPassword) {
		t.Fatal("a short password makes no admin:", err)
	}
	if needed, _ := k.NeedsSetup(k.ctx); !needed {
		t.Fatal("a refused setup leaves nothing behind")
	}
	root, err := k.Setup(k.ctx, domain.NewUser{Username: "root", DisplayName: "Root", Locale: "en"}, "password-root")
	if err != nil || !root.Admin {
		t.Fatal(root, err)
	}
	if u, err := k.Authenticate(k.ctx, "root", "password-root"); err != nil || !u.Admin {
		t.Fatal("the admin signs in like anyone:", u, err)
	}
	if needed, _ := k.NeedsSetup(k.ctx); needed {
		t.Fatal("setup is done")
	}
	if _, err := k.Setup(k.ctx, domain.NewUser{Username: "eve", DisplayName: "Eve", Locale: "en"}, "password-eve"); !errors.Is(err, service.ErrSetupDone) {
		t.Fatal("a second setup is refused:", err)
	}
	if u := k.user("bob", "Bob"); u.Admin {
		t.Fatal("members are no admins")
	}
}

func TestPasswordsAuthenticateAndProfilesUpdate(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	if _, err := k.Authenticate(k.ctx, "ana", "secret"); !errors.Is(err, domain.ErrBadCredentials) {
		t.Fatalf("a user without a password cannot log in: %v", err)
	}
	if err := k.SetPassword(k.ctx, ana.ID, "short"); !errors.Is(err, service.ErrShortPassword) {
		t.Fatal(err)
	}
	if err := k.SetPassword(k.ctx, ana.ID, "s3cret-pass"); err != nil {
		t.Fatal(err)
	}
	if u, err := k.Authenticate(k.ctx, "ana", "s3cret-pass"); err != nil || u.ID != ana.ID {
		t.Fatal(u, err)
	}
	for _, bad := range [][2]string{{"ana", "wrong"}, {"nobody", "s3cret-pass"}} {
		if _, err := k.Authenticate(k.ctx, bad[0], bad[1]); !errors.Is(err, domain.ErrBadCredentials) {
			t.Fatal(bad, err)
		}
	}
	var stored string
	k.db.QueryRow("SELECT password_hash FROM users").Scan(&stored)
	if strings.Contains(stored, "s3cret-pass") {
		t.Fatal("password stored in clear")
	}

	updated, err := k.UpdateProfile(k.ctx, ana.ID, " Aninha ", "en")
	if err != nil || updated.DisplayName != "Aninha" || updated.Locale != "en" {
		t.Fatal(updated, err)
	}
	if all, _ := k.Users(k.ctx); len(all) != 1 || all[0] != updated {
		t.Fatal(all)
	}
	if _, err := k.UpdateProfile(k.ctx, ana.ID, "Ana", "fr"); err == nil {
		t.Fatal("unsupported locale")
	}
}

func TestPronounsAreAFixedChoiceAndCanBeCleared(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	if ana.Pronouns != nil {
		t.Fatal(ana)
	}
	if err := k.SetPronouns(k.ctx, ana.ID, "they"); err != nil {
		t.Fatal(err)
	}
	if u, _ := k.User(k.ctx, ana.ID); u.Pronouns == nil || *u.Pronouns != "they" {
		t.Fatal(u)
	}
	if err := k.SetPronouns(k.ctx, ana.ID, "xyz"); err == nil {
		t.Fatal("unknown pronouns")
	}
	k.SetPronouns(k.ctx, ana.ID, "")
	if u, _ := k.User(k.ctx, ana.ID); u.Pronouns != nil {
		t.Fatal(u)
	}
}

// Sessions

func TestSessionsStartResolveAndEnd(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	token, _ := k.StartSession(k.ctx, ana.ID, 1)
	if u, err := k.SessionUser(k.ctx, token); err != nil || u.ID != ana.ID {
		t.Fatal(u, err)
	}
	k.EndSession(k.ctx, token)
	for _, gone := range []string{token, "unknown"} {
		if _, err := k.SessionUser(k.ctx, gone); !errors.Is(err, domain.ErrNotFound) {
			t.Fatal(gone, err)
		}
	}
}

func TestSessionTokensAreNotStoredInClear(t *testing.T) {
	k := newAccounts(t)
	token, _ := k.StartSession(k.ctx, k.user("ana", "Ana").ID, 1)
	var stored string
	k.db.QueryRow("SELECT token_hash FROM sessions").Scan(&stored)
	if stored == token || stored != crypto.SHA256Hex(token) {
		t.Fatal(stored)
	}
}

func TestExpiredSessionsAreRejectedAndRemoved(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	token, _ := k.StartSession(k.ctx, ana.ID, -1)
	if _, err := k.SessionUser(k.ctx, token); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal(err)
	}
	k.StartSession(k.ctx, ana.ID, 1)
	var n int
	k.db.QueryRow("SELECT count(*) FROM sessions").Scan(&n)
	if n != 1 {
		t.Fatalf("%d sessions, the expired one should be purged", n)
	}
}

func TestPasswordChangeEndsTheOtherSessions(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	keep, _ := k.StartSession(k.ctx, ana.ID, 1)
	other, _ := k.StartSession(k.ctx, ana.ID, 1)
	if err := k.ChangePassword(k.ctx, ana.ID, "new-password", keep); err != nil {
		t.Fatal(err)
	}
	if _, err := k.SessionUser(k.ctx, keep); err != nil {
		t.Fatal("the current session stays", err)
	}
	if _, err := k.SessionUser(k.ctx, other); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal("other sessions end", err)
	}
}

// Contacts

func TestPhonesChatIdsAndCodesAreStoredSealed(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	k.setPhone(ana.ID, "5511987654321")
	k.ShareChat(k.ctx, domain.Telegram, "+55 11 98765-4321", "777001")
	if chat, err := k.LinkedChat(k.ctx, ana.ID, domain.Telegram); err != nil || chat != "777001" {
		t.Fatal(chat, err)
	}
	code := k.code(ana.ID)
	for _, query := range []string{
		"SELECT phone || phone_key || chat_key || code_hash FROM contacts",
		"SELECT phone_key || chat_key || chat FROM chat_shares",
	} {
		var stored string
		k.db.QueryRow(query).Scan(&stored)
		for _, secret := range []string{"87654321", "777001", code} {
			if strings.Contains(stored, secret) {
				t.Fatalf("%s in %s", secret, stored)
			}
		}
	}
	if c, _ := k.Contacts(k.ctx, ana.ID); len(c) != 1 || c[0].Phone != "5511987654321" {
		t.Fatal(c)
	}
	if !k.confirm(ana.ID, code) {
		t.Fatal("code refused")
	}
	if id, err := k.sender("777001"); err != nil || id != ana.ID {
		t.Fatal(id, err)
	}
}

func TestSettingAPhone(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	if !k.setPhone(ana.ID, "5511911112222") || k.setPhone(ana.ID, "55 11 91111-2222") {
		t.Fatal("the same phone typed differently is not a change")
	}
	c, _ := k.Contacts(k.ctx, ana.ID)
	if want := (domain.Contact{Channel: domain.Telegram, Phone: "5511911112222"}); len(c) != 1 || c[0] != want {
		t.Fatal(c)
	}
	if !k.setPhone(ana.ID, " ") {
		t.Fatal("blank removes the phone")
	}
	if c, _ := k.Contacts(k.ctx, ana.ID); len(c) != 0 {
		t.Fatal(c)
	}
	if _, err := k.SetPhone(k.ctx, ana.ID, domain.Telegram, "abc"); err == nil {
		t.Fatal("invalid phone")
	}
	if _, err := k.SetPhone(k.ctx, ana.ID, "sms", "5511987654321"); err == nil {
		t.Fatal("unknown channel")
	}
}

func TestAnyoneMayClaimAPhoneButOnlyItsOwnerConfirmsIt(t *testing.T) {
	k := newAccounts(t)
	ana, bob := k.user("ana", "Ana"), k.user("bob", "Bob")
	// Bob claims Ana's phone first; Ana is not locked out.
	k.setPhone(bob.ID, "551187654321")
	k.setPhone(ana.ID, "5511987654321")
	bobs, anas := k.code(bob.ID), k.code(ana.ID)
	if !k.confirm(ana.ID, anas) {
		t.Fatal("owner refused")
	}
	if c, _ := k.Contacts(k.ctx, bob.ID); len(c) != 0 {
		t.Fatal("the confirmed owner drops other claims", c)
	}
	if k.confirm(bob.ID, bobs) {
		t.Fatal("dropped claim confirmed")
	}
	// A claim after confirmation can never be confirmed.
	k.setPhone(bob.ID, "5511987654321")
	if k.confirm(bob.ID, k.code(bob.ID)) {
		t.Fatal("late claim confirmed")
	}
}

func TestCodesWaitAMinuteAndStopOnceConfirmed(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	k.setPhone(ana.ID, "5511987654321")
	k.code(ana.ID)
	if _, err := k.IssueCode(k.ctx, ana.ID, domain.Telegram); !errors.Is(err, service.ErrCodeNotIssued) {
		t.Fatal("cooldown", err)
	}
	k.exec("UPDATE contacts SET code_expires_at = datetime('now', '+13 minutes')")
	if !k.confirm(ana.ID, k.code(ana.ID)) {
		t.Fatal("fresh code refused")
	}
	k.exec("UPDATE contacts SET code_expires_at = NULL")
	if _, err := k.IssueCode(k.ctx, ana.ID, domain.Telegram); !errors.Is(err, service.ErrCodeNotIssued) {
		t.Fatal("already confirmed", err)
	}
}

func TestOnlyConfirmedContactsIdentifyASender(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	k.setPhone(ana.ID, "5511987654321")
	k.ShareChat(k.ctx, domain.Telegram, "5511987654321", "42")
	if _, err := k.sender("42"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal("unverified sender", err)
	}
	k.LinkedChat(k.ctx, ana.ID, domain.Telegram)
	code := k.code(ana.ID)
	if len(code) != 6 || strings.Trim(code, "0123456789") != "" {
		t.Fatal(code)
	}
	if k.confirm(ana.ID, wrongCode(code)) || !k.confirm(ana.ID, " "+code+" ") || k.confirm(ana.ID, code) {
		t.Fatal("codes: wrong refused, right accepted once")
	}
	if id, _ := k.sender("42"); id != ana.ID {
		t.Fatal(id)
	}
	// A new phone must be confirmed again.
	k.setPhone(ana.ID, "5511900000000")
	if _, err := k.sender("42"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal(err)
	}
}

func TestCodesDieAfterTooManyWrongTries(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	k.setPhone(ana.ID, "5511987654321")
	code := k.code(ana.ID)
	for range service.MaxCodeAttempts {
		k.confirm(ana.ID, wrongCode(code))
	}
	if k.confirm(ana.ID, code) {
		t.Fatal("code alive after too many tries")
	}
	k.exec("UPDATE contacts SET code_expires_at = datetime('now', '+1 minute')")
	if !k.confirm(ana.ID, k.code(ana.ID)) {
		t.Fatal("a fresh code works")
	}
}

func TestExpiredCodesAreRefused(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	k.setPhone(ana.ID, "5511987654321")
	code := k.code(ana.ID)
	k.exec("UPDATE contacts SET code_expires_at = datetime('now', '-1 minute')")
	if k.confirm(ana.ID, code) {
		t.Fatal("expired code accepted")
	}
}

func TestPhonesSharedBeforeOrAfterSavingGetACode(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	// Shared before the phone was saved: remembered, nobody linked yet.
	if _, err := k.ShareChat(k.ctx, domain.Telegram, "+551187654321", "42"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal(err)
	}
	if _, err := k.LinkedChat(k.ctx, ana.ID, domain.Telegram); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal("no phone saved yet", err)
	}
	k.setPhone(ana.ID, "5511987654321")
	if chat, _ := k.LinkedChat(k.ctx, ana.ID, domain.Telegram); chat != "42" {
		t.Fatal(chat)
	}
	k.confirm(ana.ID, k.code(ana.ID))
	if u, err := k.ShareChat(k.ctx, domain.Telegram, "5511987654321", "42"); err != nil || u.ID != ana.ID {
		t.Fatal("sharing again names the linked user", u, err)
	}
}

func TestAChatAccountBelongsToOneUser(t *testing.T) {
	k := newAccounts(t)
	ana, bob := k.user("ana", "Ana"), k.user("bob", "Bob")
	k.setPhone(ana.ID, "5511987654321")
	k.ShareChat(k.ctx, domain.Telegram, "5511987654321", "42")
	k.LinkedChat(k.ctx, ana.ID, domain.Telegram)
	k.confirm(ana.ID, k.code(ana.ID))
	// Account 42 changes its phone to the one Bob saved, and Bob confirms it.
	k.setPhone(bob.ID, "5511911112222")
	k.ShareChat(k.ctx, domain.Telegram, "5511911112222", "42")
	if chat, _ := k.LinkedChat(k.ctx, bob.ID, domain.Telegram); chat != "42" {
		t.Fatal(chat)
	}
	if !k.confirm(bob.ID, k.code(bob.ID)) {
		t.Fatal("bob refused")
	}
	if id, _ := k.sender("42"); id != bob.ID {
		t.Fatal("moved off Ana", id)
	}
}

func TestDeletingAUserRemovesTheirContactsSharesSessionsAndPrivateMemory(t *testing.T) {
	k := newAccounts(t)
	ana := k.user("ana", "Ana")
	k.setPhone(ana.ID, "5511987654321")
	k.ShareChat(k.ctx, domain.Telegram, "5511987654321", "777001")
	k.LinkedChat(k.ctx, ana.ID, domain.Telegram)
	k.StartSession(k.ctx, ana.ID, 1)
	mem := service.NewMemory(repository.NewMemory(k.db))
	private, group := service.UserScope(ana.ID), service.GroupScope("group-1")
	for _, chat := range []string{"777001", "group-1"} { // her private chat is her account
		mem.Append(k.ctx, chat, domain.Said{Role: "user", Content: "Ana: hi"})
		mem.Compact(k.ctx, chat, 5, "summary")
	}
	for _, scope := range []string{private, group} {
		mem.WriteNote(k.ctx, scope, "people", "# People")
		mem.Write(k.ctx, scope, "- [[people]]")
	}

	if err := k.DeleteUser(k.ctx, ana.ID); err != nil {
		t.Fatal(err)
	}
	for _, table := range []string{"users", "contacts", "chat_shares", "sessions"} {
		var n int
		k.db.QueryRow("SELECT count(*) FROM " + table).Scan(&n)
		if n != 0 {
			t.Errorf("%d rows left in %s", n, table)
		}
	}
	if err := k.DeleteUser(k.ctx, ana.ID); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal("already gone", err)
	}
	for _, table := range []string{"conversation", "conversation_summary", "memories", "notes"} {
		var n int
		k.db.QueryRow("SELECT count(*) FROM " + table).Scan(&n)
		if n != 1 {
			t.Errorf("%d rows in %s, want only the group's", n, table)
		}
	}
	if m, _ := mem.Read(k.ctx, group); m != "- [[people]]" {
		t.Error("the group keeps its memory", m)
	}
}
