package readerapi

import (
	"context"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
)

func TestAccountDataIsolation(t *testing.T) {
	if os.Getenv("READER_ACCOUNT_INTEGRATION_TEST") != "true" {
		t.Skip("set READER_ACCOUNT_INTEGRATION_TEST=true to use a disposable MongoDB database")
	}
	const token = "account-isolation-test"
	t.Setenv("READER_ACCESS_TOKEN", token)
	t.Setenv("STORAGE_PROVIDER", "local")
	t.Setenv("STORAGE_LOCAL_PATH", t.TempDir())
	ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
	defer cancel()
	app, err := NewApp(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	app.db = app.client.Database("reader_scope_" + strings.ReplaceAll(uuid.NewString(), "-", "")[:20])
	defer func() {
		cleanup, stop := context.WithTimeout(context.Background(), 10*time.Second)
		defer stop()
		if err := app.db.Drop(cleanup); err != nil {
			t.Error(err)
		}
	}()

	if err := app.Migrate(ctx); err != nil {
		t.Fatal(err)
	}
	adminBook, memberBook := uuid.New(), uuid.New()
	memberContext := context.WithValue(ctx, readerContextKey{}, "member")
	for _, item := range []struct {
		context.Context
		id    uuid.UUID
		title string
	}{{ctx, adminBook, "Legacy archive"}, {memberContext, memberBook, "Member reading list"}} {
		book := parsedBook{Title: item.title, Chapters: []parsedChapter{{Title: "First", PlainText: "A short reading chapter."}}}
		if err := app.insertBook(item.Context, item.id, "", "", "EPUB", book); err != nil {
			t.Fatal(err)
		}
	}
	call := func(username, method, path, body string, status int) string {
		t.Helper()
		r := httptest.NewRequest(method, "/api"+path, strings.NewReader(body)).WithContext(ctx)
		r.Header.Set("X-Reader-Token", token)
		r.Header.Set("X-Reader-Account", username)
		w := httptest.NewRecorder()
		app.ServeHTTP(w, r)
		if w.Code != status {
			t.Fatalf("%s %s: got %d, want %d (%s)", method, path, w.Code, status, w.Body)
		}
		return w.Body.String()
	}
	credentials := `{"username":"member","password":"fixture-only-password"}`
	if response := call("reader", "POST", "/reader/accounts", credentials, 201); strings.Contains(response, "password") {
		t.Fatal("account creation exposed password details")
	}
	call("reader", "POST", "/reader/accounts", credentials, 409)
	call("member", "GET", "/reader/accounts", "", 403)
	call("reader", "POST", "/reader/authenticate", credentials, 200)
	call("reader", "POST", "/reader/authenticate", `{"username":"member","password":"wrong"}`, 401)
	if response := call("reader", "GET", "/books", "", 200); !strings.Contains(response, "Legacy archive") || strings.Contains(response, "Member reading list") {
		t.Fatalf("incorrect admin library: %s", response)
	}
	if response := call("member", "GET", "/_account/books", "", 200); !strings.Contains(response, "Member reading list") || strings.Contains(response, "Legacy archive") {
		t.Fatalf("incorrect member library: %s", response)
	}
	call("member", "GET", "/_account/books/"+adminBook.String(), "", 404)
	call("member", "DELETE", "/_account/books/"+adminBook.String(), "", 404)

	book, err := app.findBook(memberContext, memberBook)
	if err != nil {
		t.Fatal(err)
	}
	chapters, err := app.chapterSummariesForBook(memberContext, book)
	if err != nil || len(chapters) != 1 {
		t.Fatalf("missing member chapter: %v", err)
	}
	progress := `{"chapterId":"` + chapters[0].ID + `","characterPosition":12}`
	call("member", "PUT", "/_account/reader/progress/"+memberBook.String(), progress, 200)
	if response := call("member", "GET", "/_account/reader/progress/"+memberBook.String(), "", 200); !strings.Contains(response, `"characterPosition":12`) {
		t.Fatalf("saved position was not synced: %s", response)
	}
	call("reader", "GET", "/reader/progress/"+memberBook.String(), "", 404)
	bookmark := `{"chapterId":"` + chapters[0].ID + `","characterPosition":12,"note":"Member note"}`
	call("member", "POST", "/_account/reader/bookmarks/"+memberBook.String(), bookmark, 201)
	if response := call("member", "GET", "/_account/reader/bookmarks/"+memberBook.String(), "", 200); !strings.Contains(response, "Member note") {
		t.Fatalf("member's bookmark was not synced: %s", response)
	}
	call("reader", "GET", "/reader/bookmarks/"+memberBook.String(), "", 404)
	call("member", "PATCH", "/_account/reader/preferences", `{"theme":"dark"}`, 200)
	if response := call("reader", "GET", "/reader/preferences", "", 200); !strings.Contains(response, `"preferences":null`) {
		t.Fatalf("admin received member preferences: %s", response)
	}
}
