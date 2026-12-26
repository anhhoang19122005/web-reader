package readerapi

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"slices"
	"testing"
	"time"
)

func TestVoiceListHonorsLocalSelection(t *testing.T) {
	for _, tc := range []struct {
		name, selection string
		piper           bool
		want            []string
	}{
		{"both engines", "vieneu-ngoc-linh, local-duyoryx-sieutram", true, []string{localDuyOryxID, "vieneu-ngoc-linh"}},
		{"disabled engine", localDuyOryxID, false, nil},
		{"no local voices", "none", true, nil},
	} {
		t.Run(tc.name, func(t *testing.T) {
			a := &App{config: Config{
				AccessToken: "fixture-token", EdgeEnabled: true, PiperEnabled: tc.piper,
				VieNeuURL: "http://127.0.0.1:8000/v1", LocalVoiceSelection: tc.selection,
			}}
			r := httptest.NewRequest(http.MethodGet, "/api/tts/voices", nil)
			r.Header.Set("X-Reader-Token", "fixture-token")
			response := httptest.NewRecorder()
			a.ServeHTTP(response, r)
			var voices []ttsVoice
			if err := json.Unmarshal(response.Body.Bytes(), &voices); response.Code != http.StatusOK || err != nil {
				t.Fatalf("voice list returned %d: %v", response.Code, err)
			}
			var localIDs []string
			var edgeCount int
			for _, voice := range voices {
				switch voice.Provider {
				case "edge":
					edgeCount++
				case "local", "vieneu":
					localIDs = append(localIDs, voice.ID)
				}
			}
			if edgeCount != len(edgeVoices(true)) || !slices.Equal(localIDs, tc.want) {
				t.Fatalf("voice list returned local IDs %v and %d Edge voices, want %v and all Edge voices", localIDs, edgeCount, tc.want)
			}
		})
	}
}

type stalledVoiceTransport struct{ calls int }

func (s *stalledVoiceTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	s.calls++
	<-r.Context().Done()
	return nil, r.Context().Err()
}

func TestVoiceListFallsBackWithoutRepeatedWaits(t *testing.T) {
	previous := http.DefaultTransport
	transport := &stalledVoiceTransport{}
	http.DefaultTransport = transport
	defer func() { http.DefaultTransport = previous }()
	a := &App{config: Config{SaydiKeys: []string{"test-key"}, EdgeEnabled: true, PiperEnabled: true}, saydiKeys: newSaydiKeyManager([]string{"test-key"})}
	start := time.Now()
	voices := a.availableVoices(context.Background())
	if time.Since(start) > 7*time.Second || len(voices) != 5 {
		t.Fatalf("fallback took %v, voices=%v", time.Since(start), voices)
	}
	start = time.Now()
	if len(a.availableVoices(context.Background())) != 5 || transport.calls != 1 || time.Since(start) > time.Second {
		t.Fatal("provider failure was not cached")
	}
}
