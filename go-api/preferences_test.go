package readerapi

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
)

func TestValidatePreferences(t *testing.T) {
	for _, sample := range []struct {
		body  string
		valid bool
	}{
		{`{"theme":"sakura","font":"serif","fontSize":24,"lineHeight":1.8,"columnWidth":68,"motion":false,"leaves":false,"moments":false,"weather":false,"scene":"huyenhuyen","sound":"rain","ambientVolume":0.2}`, true},
		{`{"fontSize":16}`, true}, {`{"fontSize":28}`, true}, {`{"lineHeight":2.2}`, true},
		{`{"ttsVoiceId":"vi-VN-NamMinhNeural"}`, true},
		{`{"ttsDialogue":true,"ttsMaleVoiceId":"vi-VN-NamMinhNeural","ttsFemaleVoiceId":""}`, true},
		{`{"ttsDialogue":"true","ttsMaleVoiceId":12}`, false},
		{`{"ttsVoiceId":""}`, false}, {`{"ttsVoiceId":null}`, false}, {`{"ttsVoiceId":42}`, false},
		{`{"ttsVoiceId":"` + strings.Repeat("a", 257) + `"}`, false},
		{`{"sound":"brown"}`, true}, {`{"sound":"white"}`, true}, {`{"sound":"pink"}`, true},
		{`{"sound":"fan"}`, true}, {`{"sound":"rain"}`, true}, {`{"sound":"wind"}`, true},
		{`{"sound":"waves"}`, true}, {`{"sound":"stream"}`, true},
		{`{"sound":"unknown"}`, false}, {`{"sound":null}`, false}, {`{"sound":1}`, false},
		{`{}`, false}, {`{"fontSize":29}`, false}, {`{"fontSize":20.5}`, false}, {`{"lineHeight":1.85}`, false},
		{`{"columnWidth":70}`, false}, {`{"ambientVolume":0.31}`, false}, {`{"leaves":"true"}`, false}, {`{"motion":"off"}`, false}, {`{"moments":1}`, false}, {`{"weather":"yes"}`, false}, {`{"scene":"unknown"}`, false}, {`{"scene":"tutien"}`, true}, {`{"follow":"sentence"}`, true}, {`{"followFx":"wave"}`, true}, {`{"followFx":"none"}`, true}, {`{"followFx":"fire"}`, false}, {`{"followFx":1}`, false}, {`{"follow":"off"}`, true}, {`{"follow":"typewriter"}`, false}, {`{"followLead":-0.5}`, true}, {`{"followLead":1}`, true}, {`{"followLead":1.5}`, false}, {`{"followLead":0.25}`, false}, {`{"followLead":"0"}`, false}, {`{"scene":"thanhlong"}`, true}, {`{"scene":"bachho"}`, true}, {`{"scene":"chutuoc"}`, true}, {`{"scene":"huyenvu"}`, true}, {`{"scene":"hondon"}`, true}, {`{"scene":"cungky"}`, true}, {`{"scene":"daongot"}`, true}, {`{"scene":"thaothiet"}`, true},
		{`{"theme":"thanhlong"}`, true}, {`{"theme":"bachho"}`, true}, {`{"theme":"chutuoc"}`, true}, {`{"theme":"huyenvu"}`, true}, {`{"theme":"hondon"}`, true}, {`{"theme":"cungky"}`, true}, {`{"theme":"daongot"}`, true}, {`{"theme":"thaothiet"}`, true}, {`{"theme":"invalid"}`, false}, {`{"font":null}`, false}, {`{"enabled":true}`, false}, {`{"userId":"other"}`, false},
	} {
		var values map[string]json.RawMessage
		if err := json.Unmarshal([]byte(sample.body), &values); err != nil {
			t.Fatal(err)
		}
		set, valid := validatePreferences(values)
		if valid != sample.valid {
			t.Fatalf("%s: valid=%v", sample.body, valid)
		}
		if valid && len(set) != len(values) {
			t.Fatal("patch must update only submitted fields")
		}
	}
}

func TestPreferencesMongoIntegration(t *testing.T) {
	if os.Getenv("READER_INTEGRATION_TEST") != "true" {
		t.Skip("set READER_INTEGRATION_TEST=true with MongoDB credentials")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 40*time.Second)
	defer cancel()
	app, err := NewApp(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	// A unique test database protects the real user's preferences and progress.
	app.db = app.client.Database("rpt_" + strings.ReplaceAll(uuid.NewString(), "-", ""))
	defer func() {
		cleanup, done := context.WithTimeout(context.Background(), 10*time.Second)
		defer done()
		if err := app.db.Drop(cleanup); err != nil {
			t.Error(err)
		}
	}()
	request := func(method, body string, status int) preferencesDocument {
		r := httptest.NewRequest(method, "/api/reader/preferences", strings.NewReader(body)).WithContext(ctx)
		r.Header.Set("X-Reader-Token", app.config.AccessToken)
		w := httptest.NewRecorder()
		app.ServeHTTP(w, r)
		if w.Code != status {
			t.Fatalf("%s: status=%d body=%s", method, w.Code, w.Body.String())
		}
		var result preferencesDocument
		if status == 200 && json.Unmarshal(w.Body.Bytes(), &result) != nil {
			t.Fatal("invalid response")
		}
		return result
	}
	if request(http.MethodGet, "", 200).Preferences != nil {
		t.Fatal("new user must have no preferences")
	}
	request(http.MethodPatch, `{"font":"serif","fontSize":24}`, 200)
	request(http.MethodPatch, `{"theme":"ocean"}`, 200)
	request(http.MethodPatch, `{"sound":"stream"}`, 200)
	request(http.MethodPatch, `{"fontSize":99}`, 400)
	for _, font := range []string{"sans", "serif", "literata", "merriweather", "lora", "noto-serif", "crimson-pro", "be-vietnam-pro"} {
		request(http.MethodPatch, `{"font":"`+font+`"}`, 200)
	}
	request(http.MethodPatch, `{"font":"comic-sans"}`, 400)
	for _, theme := range []string{"rungsuong", "hoguong", "bienbinhminh", "cucquang", "nganha", "tinhvan"} {
		request(http.MethodPatch, `{"theme":"`+theme+`"}`, 200)
	}
	request(http.MethodPatch, `{"theme":"khongco"}`, 400)
	request(http.MethodPatch, `{"theme":"ocean"}`, 200)
	request(http.MethodPatch, `{"font":"serif"}`, 200)
	result := request(http.MethodGet, "", 200)
	if result.Preferences["font"] != "serif" || result.Preferences["theme"] != "ocean" || result.Preferences["fontSize"] != float64(24) || result.Preferences["sound"] != "stream" || result.UpdatedAt == nil {
		t.Fatalf("partial patches lost fields: %+v", result)
	}
}
