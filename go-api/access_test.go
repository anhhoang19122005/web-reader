package readerapi

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestPrivateAPI(t *testing.T) {
	app := &App{config: Config{AccessToken: "private-test-token"}}
	for _, token := range []string{"", "wrong", "private-test-token"} {
		r := httptest.NewRequest(http.MethodGet, "/api/health", nil)
		r.Header.Set("X-Reader-Token", token)
		w := httptest.NewRecorder()
		app.ServeHTTP(w, r)
		want := http.StatusUnauthorized
		if token == "private-test-token" {
			want = http.StatusOK
		}
		if w.Code != want {
			t.Fatalf("token %q: got %d, want %d", token, w.Code, want)
		}
	}
}

func TestSignedAudioLink(t *testing.T) {
	app := &App{config: Config{AccessToken: "private-test-token"}}
	path := "/tts/audio/00000000-0000-0000-0000-000000000001"
	ctx := context.Background()
	signed := app.signAudioURL(ctx, path)
	other := &App{config: Config{AccessToken: "other-token"}}
	for name, c := range map[string]struct {
		method, url string
		want        bool
	}{
		"valid":          {http.MethodGet, "/api" + signed, true},
		"head":           {http.MethodHead, "/api" + signed, true},
		"unsigned":       {http.MethodGet, "/api" + path, false},
		"other id":       {http.MethodGet, "/api" + strings.Replace(signed, "0001", "0002", 1), false},
		"other endpoint": {http.MethodGet, "/api/books" + signed[len(path):], false},
		"post":           {http.MethodPost, "/api" + signed, false},
		"other token":    {http.MethodGet, "/api" + other.signAudioURL(ctx, path), false},
		"expired":        {http.MethodGet, "/api" + path + "?expires=1&sig=" + app.audioSignature(path, "1"), false},
	} {
		if _, got := app.signedAudioReader(httptest.NewRequest(c.method, c.url, nil)); got != c.want {
			t.Errorf("%s: got %v, want %v", name, got, c.want)
		}
	}
	// A signed link opens only the audio route; anything else still needs the token.
	w := httptest.NewRecorder()
	app.ServeHTTP(w, httptest.NewRequest(http.MethodGet, "/api/health?"+strings.SplitN(signed, "?", 2)[1], nil))
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("signed query on /health: got %d", w.Code)
	}
	if app.signAudioURL(ctx, path) == path || (&App{}).signAudioURL(ctx, path) != path {
		t.Fatal("links must be signed only when the API is private")
	}
	member := context.WithValue(ctx, readerContextKey{}, "member")
	memberURL := app.signAudioURL(member, path)
	if username, valid := app.signedAudioReader(httptest.NewRequest(http.MethodGet, memberURL, nil)); !valid || username != "member" {
		t.Fatal("the signed link must carry the member's identity")
	}
	if _, valid := app.signedAudioReader(httptest.NewRequest(http.MethodGet, strings.Replace(memberURL, "reader=member", "reader=reader", 1), nil)); valid {
		t.Fatal("a signed link must reject a changed identity")
	}
}

func TestAccountAdministrationRequiresTrustedAdmin(t *testing.T) {
	for _, test := range []struct {
		configured, supplied, username string
		want                           int
	}{
		{"token", "", "reader", http.StatusUnauthorized},
		{"", "", "reader", http.StatusNotFound},
		{"token", "token", "member", http.StatusForbidden},
	} {
		app := &App{config: Config{AccessToken: test.configured}}
		request := httptest.NewRequest(http.MethodPost, "/api/reader/accounts", strings.NewReader("{}"))
		request.Header.Set("X-Reader-Token", test.supplied)
		request.Header.Set("X-Reader-Account", test.username)
		response := httptest.NewRecorder()
		app.ServeHTTP(response, request)
		if response.Code != test.want {
			t.Errorf("got %d, want %d", response.Code, test.want)
		}
	}
	if readerID(context.Background()) != singleUserID {
		t.Fatal("admin must retain the existing data owner")
	}
}
