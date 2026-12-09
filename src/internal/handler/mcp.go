package handler

import (
	"context"
	"encoding/json"
	"log/slog"
	"net/http"

	"github.com/modelcontextprotocol/go-sdk/mcp"

	"chatice/src/internal/service"
)

// mcp serves the tool registry over streamable HTTP: the same names, schemas and checks as
// everywhere else. Stateless JSON: every tool is a plain request and response.
func (s *server) mcp() http.Handler {
	srv := mcp.NewServer(&mcp.Implementation{Name: "chatice", Version: "1"}, &mcp.ServerOptions{Instructions: service.Guide})
	for _, spec := range s.Tools.Specs() {
		srv.AddTool(&mcp.Tool{Name: spec.Name, Description: spec.Description, InputSchema: spec.Schema}, s.runTool(spec.Name))
	}
	// DNS-rebinding protection is off: without a bearer token a request goes nowhere, and a
	// browser tricked into calling has none. It would also refuse a reverse proxy on localhost.
	return mcp.NewStreamableHTTPHandler(func(*http.Request) *mcp.Server { return srv },
		&mcp.StreamableHTTPOptions{Stateless: true, JSONResponse: true, DisableLocalhostProtection: true})
}

func (s *server) runTool(name string) mcp.ToolHandler {
	return func(ctx context.Context, req *mcp.CallToolRequest) (*mcp.CallToolResult, error) {
		out, err := s.Tools.Call(ctx, name, req.Params.Arguments)
		if err != nil {
			out = map[string]string{"error": err.Error()}
		}
		text, merr := json.Marshal(out)
		if merr != nil {
			return nil, merr
		}

		return &mcp.CallToolResult{Content: []mcp.Content{&mcp.TextContent{Text: string(text)}}, StructuredContent: out, IsError: err != nil}, nil
	}
}

// bearer lets through requests carrying a live access token.
func (s *server) bearer(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		token, ok := bearerToken(r)
		if !ok {
			s.challenge(w)

			return
		}
		u, err := s.OAuth.User(r.Context(), token)
		if err != nil {
			s.challenge(w)

			return
		}
		slog.InfoContext(r.Context(), "mcp request", "user", u.ID)
		next.ServeHTTP(w, r)
	})
}
