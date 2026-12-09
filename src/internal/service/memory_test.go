package service_test

import (
	"context"
	"database/sql"
	"reflect"
	"strings"
	"testing"

	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func newMemory(t *testing.T) (*service.Memory, *sql.DB) {
	t.Helper()
	db, err := database.Open(context.Background(), ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })

	return service.NewMemory(repository.NewMemory(db)), db
}

func said(role, content string) domain.Said { return domain.Said{Role: role, Content: content} }

func TestHistoryIsOrderedAndIsolatedPerChat(t *testing.T) {
	m, _ := newMemory(t)
	ctx := context.Background()
	m.Append(ctx, "a", said("user", "Ana: hi"), said("assistant", "hello"))
	m.Append(ctx, "b", said("user", "Bob: yo"))
	a, err := m.History(ctx, "a")
	if err != nil {
		t.Fatal(err)
	}
	if want := []domain.Said{said("user", "Ana: hi"), said("assistant", "hello")}; !reflect.DeepEqual(a, want) {
		t.Fatal(a)
	}
	if b, _ := m.History(ctx, "b"); len(b) != 1 {
		t.Fatal(b)
	}
	if s, _ := m.Summary(ctx, "a"); s != "" {
		t.Fatal("no summary yet", s)
	}
}

func TestCompactKeepsTheNewestTurnsAndStoresTheSummary(t *testing.T) {
	m, _ := newMemory(t)
	ctx := context.Background()
	for _, s := range []string{"1", "2", "3", "4"} {
		m.Append(ctx, "a", said("user", s))
	}
	m.Append(ctx, "b", said("user", "other"))
	m.Compact(ctx, "a", 2, "old stuff")
	m.Compact(ctx, "a", 2, "newer")
	if h, _ := m.History(ctx, "a"); !reflect.DeepEqual(h, []domain.Said{said("user", "3"), said("user", "4")}) {
		t.Fatal(h)
	}
	if s, _ := m.Summary(ctx, "a"); s != "newer" {
		t.Fatal(s)
	}
	if h, _ := m.History(ctx, "b"); len(h) != 1 {
		t.Fatal("other chats untouched", h)
	}
}

func TestNotesAreWrittenReadListedAndDeletedPerScope(t *testing.T) {
	m, _ := newMemory(t)
	ctx := context.Background()
	m.WriteNote(ctx, "user:1", "market", "# Markets\nBig market = Assai")
	m.WriteNote(ctx, "user:1", "bills", "# Bills")
	m.WriteNote(ctx, "user:2", "bills", "# Bob's bills")
	if n, _ := m.Note(ctx, "user:1", "market"); n != "# Markets\nBig market = Assai" {
		t.Fatal(n)
	}
	list, _ := m.Notes(ctx, "user:1")
	if want := []domain.Note{{Slug: "bills", Title: "# Bills"}, {Slug: "market", Title: "# Markets"}}; !reflect.DeepEqual(list, want) {
		t.Fatal(list)
	}
	m.WriteNote(ctx, "user:1", "market", "  ")
	if _, err := m.Note(ctx, "user:1", "market"); err == nil || !strings.Contains(err.Error(), "note_list") {
		t.Fatal("blank content deletes", err)
	}
	if n, _ := m.Note(ctx, "user:2", "bills"); n != "# Bob's bills" {
		t.Fatal("scopes are separate", n)
	}
}

func TestMemoryIsPerScopeAndOnlyLinksItsOwnNotes(t *testing.T) {
	m, _ := newMemory(t)
	ctx := context.Background()
	m.WriteNote(ctx, "group:g", "rules", "# Rules")
	if err := m.Write(ctx, "user:1", "- [[rules]]"); err == nil || !strings.Contains(err.Error(), "rules") {
		t.Fatal("another scope's note is missing here", err)
	}
	if err := m.Write(ctx, "group:g", "- House rules: [[rules]] [[unclosed"); err != nil {
		t.Fatal(err)
	}
	if s, _ := m.Read(ctx, "group:g"); s != "- House rules: [[rules]] [[unclosed" {
		t.Fatal(s)
	}
	if s, _ := m.Read(ctx, "user:1"); s != "" {
		t.Fatal(s)
	}
	if err := m.Write(ctx, "user:1", strings.Repeat("é", service.MemoryMax+1)); err == nil {
		t.Fatal("too long")
	}
}

func TestBadSlugsAndOversizedNotesAreRejected(t *testing.T) {
	m, _ := newMemory(t)
	ctx := context.Background()
	for _, slug := range []string{"", "-x", "Upper", "a b", "a/b", strings.Repeat("a", 65)} {
		if err := m.WriteNote(ctx, "user:1", slug, "x"); err == nil {
			t.Errorf("slug %q accepted", slug)
		}
	}
	if err := m.WriteNote(ctx, "user:1", "ok-1", strings.Repeat("a", service.NoteMax+1)); err == nil {
		t.Error("oversized note accepted")
	}
	if err := m.WriteNote(ctx, "user:1", "ok-1", "fine"); err != nil {
		t.Error(err)
	}
}

func TestChatsScopesAndTextsAreStoredSealed(t *testing.T) {
	m, db := newMemory(t)
	ctx := context.Background()
	m.Append(ctx, "chat-123", said("user", "Ana: secret coffee"))
	m.Compact(ctx, "chat-123", 5, "secret summary")
	m.WriteNote(ctx, "group:chat-123", "secret-note", "secret note text")
	m.Write(ctx, "group:chat-123", "secret memory [[secret-note]]")
	var dump string
	db.QueryRow(`SELECT group_concat(v, ' ') FROM (
		SELECT chat || content AS v FROM conversation UNION ALL SELECT chat || summary FROM conversation_summary
		UNION ALL SELECT scope || content FROM memories UNION ALL SELECT scope || content FROM notes)`).Scan(&dump)
	if dump == "" || strings.Contains(dump, "secret") || strings.Contains(dump, "chat-123") {
		t.Fatal(dump)
	}
}
