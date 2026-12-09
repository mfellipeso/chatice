package i18n

import (
	"maps"
	"slices"
	"testing"
)

func TestEveryLocaleHasEveryKey(t *testing.T) {
	want := slices.Sorted(maps.Keys(catalogs["en"]))
	for locale, c := range catalogs {
		if got := slices.Sorted(maps.Keys(c)); !slices.Equal(got, want) {
			t.Errorf("%s: %v, want %v", locale, got, want)
		}
	}
}

func TestTranslatesFillsAndFallsBack(t *testing.T) {
	if got := T("pt-BR", "telegram.share_button"); got != "Compartilhar meu telefone" {
		t.Error(got)
	}
	if got := T("fr", "telegram.share_button"); got != "Share my phone number" {
		t.Error("an unknown locale falls back to English:", got)
	}
	if got := T("en", "no.such.key"); got != "no.such.key" {
		t.Error(got)
	}
	if got := T("en", "telegram.linked", "{name}", "Ana"); got != "Done, Ana! Your Telegram is linked. You can talk to me now." {
		t.Error(got)
	}
}
