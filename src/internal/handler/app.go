package handler

import (
	"io/fs"
	"net/http"
	"strings"
)

// app serves the built browser app: its files, and index.html for every app route.
// Vite fingerprints everything under /assets/, so those are cached for good.
func (s *server) app() http.Handler {
	files := http.FileServerFS(s.App)

	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if strings.HasPrefix(r.URL.Path, "/api/") {
			fail(w, http.StatusNotFound, "no such route")

			return
		}
		name := strings.TrimPrefix(r.URL.Path, "/")
		if info, err := fs.Stat(s.App, name); name != "" && err == nil && !info.IsDir() {
			if strings.HasPrefix(name, "assets/") {
				w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
			}
			files.ServeHTTP(w, r)

			return
		}
		index, err := fs.ReadFile(s.App, "index.html")
		if err != nil {
			http.Error(w, "the web app is not built: run mise run build", http.StatusServiceUnavailable)

			return
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Header().Set("Cache-Control", "no-cache")
		w.Write(index)
	})
}
