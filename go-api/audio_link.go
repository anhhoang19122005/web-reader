package readerapi

import (
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"strconv"
	"strings"
	"time"
)

// The browser fetches audio straight from the tunnel, not through the web proxy,
// so it cannot send X-Reader-Token; a signed, expiring link stands in for it.
// The web caches a generate response for 24 h, so links outlive that.
const audioLinkTTL = 48 * time.Hour

func (a *App) audioSignature(path, expires string) string {
	mac := hmac.New(sha256.New, []byte(a.config.AccessToken))
	mac.Write([]byte(path + "|" + expires))
	return hex.EncodeToString(mac.Sum(nil))
}

// signAudioURL turns "/tts/audio/<id>" into a link usable without the API token.
func (a *App) signAudioURL(ctx context.Context, path string) string {
	if a.config.AccessToken == "" {
		return path
	}
	expires := strconv.FormatInt(time.Now().Add(audioLinkTTL).Unix(), 10)
	if username := readerUsername(ctx); username != adminUsername {
		path += "?reader=" + username
		return path + "&expires=" + expires + "&sig=" + a.audioSignature(path, expires)
	}
	return path + "?expires=" + expires + "&sig=" + a.audioSignature(path, expires)
}

func (a *App) signedAudioReader(r *http.Request) (string, bool) {
	path := strings.TrimPrefix(r.URL.Path, "/api")
	if (r.Method != http.MethodGet && r.Method != http.MethodHead) || !strings.HasPrefix(path, "/tts/audio/") {
		return "", false
	}
	expires := r.URL.Query().Get("expires")
	seconds, err := strconv.ParseInt(expires, 10, 64)
	if err != nil || time.Now().Unix() > seconds {
		return "", false
	}
	username := r.URL.Query().Get("reader")
	if username == "" {
		username = adminUsername
	} else if accountNamePattern.MatchString(username) {
		path += "?reader=" + username
	} else {
		return "", false
	}
	return username, hmac.Equal([]byte(r.URL.Query().Get("sig")), []byte(a.audioSignature(path, expires)))
}
