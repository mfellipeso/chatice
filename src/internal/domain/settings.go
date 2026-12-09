package domain

// AI is an AI service the admin added: a provider, a model and its key.
type AI struct {
	ID       int64  `json:"id"`
	Provider string `json:"provider"`
	Model    string `json:"model"`
	APIKey   string `json:"api_key"`
}

// AIs are the AI services the admin added; the agent talks to the Active one.
type AIs struct {
	Active int64 `json:"active"`
	List   []AI  `json:"list"`
}

// Current is the active AI; false when there is none.
func (a AIs) Current() (AI, bool) {
	for _, ai := range a.List {
		if ai.ID == a.Active {
			return ai, true
		}
	}

	return AI{}, false
}

// TelegramBot is the bot the admin connected: its token, its @username (from Telegram) and
// whether the admin switched it off.
type TelegramBot struct {
	Token    string `json:"token"`
	Username string `json:"username"`
	Off      bool   `json:"off"`
}
