package service_test

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"strings"
	"testing"

	"chatice/src/internal/domain"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
)

func newOAuth(t *testing.T) (*service.OAuth, domain.User) {
	k := newAccounts(t)

	return service.NewOAuth(repository.NewOAuth(k.db)), k.user("ana", "Ana")
}

const verifier = "a-very-long-pkce-code-verifier-with-enough-entropy-0123456789"

func challenge(v string) string {
	sum := sha256.Sum256([]byte(v))

	return base64.RawURLEncoding.EncodeToString(sum[:])
}

func request(c domain.OAuthClient) domain.AuthorizeRequest {
	return domain.AuthorizeRequest{ResponseType: "code", ClientID: c.ID, RedirectURI: c.RedirectURIs[0],
		CodeChallenge: challenge(verifier), CodeChallengeMethod: "S256"}
}

func TestClientsRegisterWithAcceptableRedirects(t *testing.T) {
	o, _ := newOAuth(t)
	ctx := context.Background()
	for _, uris := range [][]string{nil, {"http://evil.example/cb"}, {"https://a.example/cb", "javascript://x"}, {"ftp//x"}} {
		if _, err := o.Register(ctx, "x", uris); err == nil {
			t.Error("accepted", uris)
		}
	}
	for _, uri := range []string{"https://a.example/cb", "http://localhost:8080/cb", "http://127.0.0.1/cb", "http://[::1]:9/cb", "com.example.app://cb"} {
		if _, err := o.Register(ctx, "x", []string{uri}); err != nil {
			t.Error(uri, err)
		}
	}
	c, err := o.Register(ctx, "  "+strings.Repeat("é", 90), []string{"https://a.example/cb"})
	if err != nil || len([]rune(c.Name)) != 80 || len(c.ID) != 64 {
		t.Fatal(c, err)
	}
	if c, _ := o.Register(ctx, " ", []string{"https://a.example/cb"}); c.Name != "MCP client" {
		t.Fatal(c.Name)
	}
}

func TestAuthorizationRequestsAreChecked(t *testing.T) {
	o, ana := newOAuth(t)
	ctx := context.Background()
	c, _ := o.Register(ctx, "GPT", []string{"https://a.example/cb"})
	if got, err := o.Check(ctx, request(c)); err != nil || got.Name != "GPT" {
		t.Fatal(got, err)
	}
	for _, bad := range []func(*domain.AuthorizeRequest){
		func(r *domain.AuthorizeRequest) { r.ClientID = "nope" },
		func(r *domain.AuthorizeRequest) { r.RedirectURI = "https://a.example/other" },
		func(r *domain.AuthorizeRequest) { r.ResponseType = "token" },
		func(r *domain.AuthorizeRequest) { r.CodeChallenge = "short" },
		func(r *domain.AuthorizeRequest) { r.CodeChallengeMethod = "plain" },
	} {
		r := request(c)
		bad(&r)
		if _, err := o.Check(ctx, r); err == nil {
			t.Errorf("%+v accepted", r)
		}
		if _, err := o.Approve(ctx, r, ana.ID); err == nil {
			t.Errorf("%+v approved", r)
		}
	}
}

func TestCodesAreSingleUseAndMatchTheirRequest(t *testing.T) {
	o, ana := newOAuth(t)
	ctx := context.Background()
	c, _ := o.Register(ctx, "GPT", []string{"https://a.example/cb"})
	code, err := o.Approve(ctx, request(c), ana.ID)
	if err != nil {
		t.Fatal(err)
	}
	for _, bad := range [][3]string{{"other", c.RedirectURIs[0], verifier}, {c.ID, "https://a.example/x", verifier}, {c.ID, c.RedirectURIs[0], "wrong-verifier"}} {
		code, _ := o.Approve(ctx, request(c), ana.ID)
		if _, err := o.Exchange(ctx, code, bad[0], bad[1], bad[2]); !errors.Is(err, domain.ErrInvalidGrant) {
			t.Error(bad, err)
		}
	}
	tokens, err := o.Exchange(ctx, code, c.ID, c.RedirectURIs[0], verifier)
	if err != nil {
		t.Fatal(err)
	}
	if u, err := o.User(ctx, tokens.Access); err != nil || u.ID != ana.ID {
		t.Fatal(u, err)
	}
	if _, err := o.Exchange(ctx, code, c.ID, c.RedirectURIs[0], verifier); !errors.Is(err, domain.ErrInvalidGrant) {
		t.Fatal("replay", err)
	}
}

func TestRefreshTokensRotateAndAreNoAccessTokens(t *testing.T) {
	o, ana := newOAuth(t)
	ctx := context.Background()
	c, _ := o.Register(ctx, "GPT", []string{"https://a.example/cb"})
	code, _ := o.Approve(ctx, request(c), ana.ID)
	t1, _ := o.Exchange(ctx, code, c.ID, c.RedirectURIs[0], verifier)
	if _, err := o.User(ctx, t1.Refresh); !errors.Is(err, domain.ErrNotFound) {
		t.Fatal("a refresh token is not an access token", err)
	}
	if _, err := o.Refresh(ctx, t1.Refresh, "other-client"); !errors.Is(err, domain.ErrInvalidGrant) {
		t.Fatal(err)
	}
	t2, err := o.Refresh(ctx, t1.Refresh, c.ID)
	if err != nil {
		t.Fatal(err)
	}
	if u, _ := o.User(ctx, t2.Access); u.ID != ana.ID {
		t.Fatal(u)
	}
	if _, err := o.Refresh(ctx, t1.Refresh, c.ID); !errors.Is(err, domain.ErrInvalidGrant) {
		t.Fatal("the old refresh token is revoked", err)
	}
}
