package config

import (
	"slices"
	"testing"
)

func env(pairs map[string]string) Config {
	return From(func(k string) string { return pairs[k] })
}

func TestDefaults(t *testing.T) {
	c := env(nil)
	if c.DBPath != "chatice.db" || c.LogDir != "logs" || c.Env != "dev" || c.Bind != "127.0.0.1:3000" ||
		c.DefaultLocale != "pt-BR" || c.PublicURL != "http://localhost:3000" || len(c.AllowedChats) != 0 {
		t.Fatalf("%+v", c)
	}
}

func TestParsesListsAndIgnoresBlanks(t *testing.T) {
	c := env(map[string]string{
		"ALLOWED_CHATS": " -100123, ,456 ",
		"DB_PATH":       "other.db",
		"PUBLIC_URL":    "https://chatice.example/",
	})
	if !slices.Equal(c.AllowedChats, []string{"-100123", "456"}) || c.DBPath != "other.db" || c.PublicURL != "https://chatice.example" {
		t.Fatalf("%+v", c)
	}
}
