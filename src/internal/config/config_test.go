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
	if c.OllamaBaseURL != "https://ollama.com" || c.OllamaAPIKey != "" || c.OllamaModel != "deepseek-v4.1-flash:1017" ||
		c.DBPath != "chatice.db" || c.LogDir != "logs" || c.Env != "dev" || c.Bind != "127.0.0.1:3000" ||
		c.DefaultLocale != "pt-BR" || c.AdminPassword != "" || c.PublicURL != "http://localhost:3000" ||
		c.TelegramToken != "" || len(c.AllowedChats) != 0 {
		t.Fatalf("%+v", c)
	}
}

func TestParsesListsAndIgnoresBlanks(t *testing.T) {
	c := env(map[string]string{
		"ALLOWED_CHATS":      " -100123, ,456 ",
		"OLLAMA_MODEL":       "other",
		"ADMIN_PASSWORD":     "s3cret",
		"TELEGRAM_BOT_TOKEN": "123:abc",
		"PUBLIC_URL":         "https://chatice.example/",
	})
	if !slices.Equal(c.AllowedChats, []string{"-100123", "456"}) || c.OllamaModel != "other" ||
		c.AdminPassword != "s3cret" || c.TelegramToken != "123:abc" || c.PublicURL != "https://chatice.example" {
		t.Fatalf("%+v", c)
	}
}
