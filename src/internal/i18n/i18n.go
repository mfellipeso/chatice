// Package i18n translates the texts the bots send on their own (never the agent's replies).
// The web app keeps its own catalogs.
package i18n

import (
	"embed"
	"encoding/json"
	"strings"
)

//go:embed locales/*.json
var files embed.FS

// catalogs by locale; a catalog that does not parse fails at start, not on a send.
var catalogs = func() map[string]map[string]string {
	all := map[string]map[string]string{}
	for _, locale := range []string{"en", "pt-BR"} {
		raw, err := files.ReadFile("locales/" + locale + ".json")
		if err != nil {
			panic(err)
		}
		c := map[string]string{}
		if err := json.Unmarshal(raw, &c); err != nil {
			panic(err)
		}
		all[locale] = c
	}

	return all
}()

// T is key's text in locale, falling back to English, then to the key itself; vars are
// placeholder and value pairs, e.g. "{name}", "Ana".
func T(locale, key string, vars ...string) string {
	text, ok := catalogs[locale][key]
	if !ok {
		text, ok = catalogs["en"][key]
	}
	if !ok {
		text = key
	}

	return strings.NewReplacer(vars...).Replace(text)
}
