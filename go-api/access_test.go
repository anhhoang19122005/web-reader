package readerapi

import (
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
	signed := app.signAudioURL(path)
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
		"other token":    {http.MethodGet, "/api" + other.signAudioURL(path), false},
		"expired":        {http.MethodGet, "/api" + path + "?expires=1&sig=" + app.audioSignature(path, "1"), false},
	} {
		if got := app.signedAudioRequest(httptest.NewRequest(c.method, c.url, nil)); got != c.want {
			t.Errorf("%s: got %v, want %v", name, got, c.want)
		}
	}
	// A signed link opens only the audio route; anything else still needs the token.
	w := httptest.NewRecorder()
	app.ServeHTTP(w, httptest.NewRequest(http.MethodGet, "/api/health?"+strings.SplitN(signed, "?", 2)[1], nil))
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("signed query on /health: got %d", w.Code)
	}
	if app.signAudioURL(path) == path || (&App{}).signAudioURL(path) != path {
		t.Fatal("links must be signed only when the API is private")
	}
}
