// Package config reads the runtime configuration from the environment (loaded from .env by mise).
package config

import (
	"os"
	"strings"
)

// Secrets the admin sets in the app (the AI's key, the bot token) live sealed in the database,
// not here.
type Config struct {
	DBPath string
	// DBKey derives the keys of the encrypted fields and blind indexes.
	DBKey string
	// AllowedChats are the group chats the bot answers in; empty logs incoming chat ids instead.
	AllowedChats []string
	LogDir       string
	Env          string
	Bind         string
	// DefaultLocale is for people the bot does not know yet.
	DefaultLocale string
	// PublicURL has no trailing slash: OAuth issuer and MCP resource identifier.
	PublicURL string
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
		DBPath:        v("DB_PATH", "chatice.db"),
		DBKey:         v("DB_KEY", ""),
		AllowedChats:  chats,
		LogDir:        v("LOG_DIR", "logs"),
		Env:           v("APP_ENV", "dev"),
		Bind:          v("BIND", "127.0.0.1:3000"),
		DefaultLocale: v("DEFAULT_LOCALE", "pt-BR"),
		PublicURL:     strings.TrimRight(v("PUBLIC_URL", "http://localhost:3000"), "/"),
	}
}

// Load reads the process environment.
func Load() Config { return From(os.Getenv) }
