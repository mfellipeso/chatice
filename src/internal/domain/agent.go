package domain

// Said is one stored conversation turn: role "user" or "assistant".
type Said struct {
	Role    string
	Content string
}

// Note is a note of the agent's long-term memory: its slug and title (first line).
type Note struct {
	Slug  string `json:"slug"`
	Title string `json:"title"`
}
