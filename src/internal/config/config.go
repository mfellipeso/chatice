// Package config reads the runtime configuration from the environment (loaded from .env by mise).
package config

import (
	"os"
	"strings"
)

type Config struct {
	OllamaBaseURL string
	OllamaAPIKey  string
	OllamaModel   string
	DBPath        string
	// DBKey derives the keys of the encrypted fields and blind indexes.
	DBKey string
	// AllowedChats are the group chats the bot answers in; empty logs incoming chat ids instead.
	AllowedChats []string
	LogDir       string
	Env          string
	Bind         string
	// DefaultLocale is for people the bot does not know yet.
	DefaultLocale string
	// AdminPassword enables /admin; empty disables it.
	AdminPassword string
	// PublicURL has no trailing slash: OAuth issuer and MCP resource identifier.
	PublicURL string
	// TelegramToken from @BotFather; empty disables Telegram.
	TelegramToken string
}

// From reads the configuration through get; blank values fall back to the defaults.
func From(get func(string) string) Config {
	v := func(k, fallback string) string {
		if s := strings.TrimSpace(get(k)); s != "" {
			return s
		}

		return fallback
	}
	var chats []string
	for c := range strings.SplitSeq(v("ALLOWED_CHATS", ""), ",") {
		if c = strings.TrimSpace(c); c != "" {
			chats = append(chats, c)
		}
	}

	return Config{
		OllamaBaseURL: v("OLLAMA_BASE_URL", "https://ollama.com"),
		OllamaAPIKey:  v("OLLAMA_API_KEY", ""),
		OllamaModel:   v("OLLAMA_MODEL", "deepseek-v4.1-flash:1017"),
		DBPath:        v("DB_PATH", "chatice.db"),
		DBKey:         v("DB_KEY", ""),
		AllowedChats:  chats,
		LogDir:        v("LOG_DIR", "logs"),
		Env:           v("APP_ENV", "dev"),
		Bind:          v("BIND", "127.0.0.1:3000"),
		DefaultLocale: v("DEFAULT_LOCALE", "pt-BR"),
		AdminPassword: v("ADMIN_PASSWORD", ""),
		PublicURL:     strings.TrimRight(v("PUBLIC_URL", "http://localhost:3000"), "/"),
		TelegramToken: v("TELEGRAM_BOT_TOKEN", ""),
	}
}

// Load reads the process environment.
func Load() Config { return From(os.Getenv) }
