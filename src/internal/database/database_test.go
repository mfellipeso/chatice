package database_test

import (
	"context"
	"testing"
	"time"

	"chatice/src/internal/database"
)

func TestMigrationsGoDownAndUpAgain(t *testing.T) {
	ctx := context.Background()
	db, err := database.Open(ctx, ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	p, err := database.Migrations(db)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := p.DownTo(ctx, 0); err != nil {
		t.Fatal(err)
	}
	var left string
	db.QueryRow("SELECT COALESCE(group_concat(name), '') FROM sqlite_master WHERE name NOT IN ('goose_db_version', 'sqlite_sequence') AND name NOT LIKE 'sqlite_autoindex%'").Scan(&left)
	if left != "" {
		t.Fatalf("left after down: %s", left)
	}
	if _, err := p.Up(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestForeignKeysAreEnforced(t *testing.T) {
	db, err := database.Open(context.Background(), ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	if _, err := db.Exec("INSERT INTO shopping_items (list_id, item) VALUES (999, 'x')"); err == nil {
		t.Fatal("orphan item accepted")
	}
}

func TestLocaltimeIsTheServerClock(t *testing.T) {
	db, err := database.Connect(":memory:")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	var got string
	db.QueryRow("SELECT date('now', 'localtime')").Scan(&got)
	if want := time.Now().Format(time.DateOnly); got != want {
		t.Fatalf("localtime %s, want %s", got, want)
	}
}
