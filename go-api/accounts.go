package readerapi

import (
	"context"
	"net/http"
	"regexp"
	"strings"

	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

const (
	adminUsername      = "reader"
	accountsCollection = "reader_accounts"
)

type readerContextKey struct{}

var accountNamePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{2,31}$`)

var dummyPasswordHash = []byte("$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy")

func readerUsername(ctx context.Context) string {
	if username, ok := ctx.Value(readerContextKey{}).(string); ok && username != "" {
		return username
	}
	return adminUsername
}

func readerID(ctx context.Context) string {
	if username := readerUsername(ctx); username != adminUsername {
		return username
	}
	return singleUserID
}

type readerAccount struct {
	Username     string `bson:"_id" json:"username"`
	PasswordHash []byte `bson:"passwordHash" json:"-"`
}

type accountCredentials struct {
	Username string `json:"username"`
	Password string `json:"password"`
}

func (a *App) authenticateAccount(w http.ResponseWriter, r *http.Request) *apiError {
	var input accountCredentials
	invalid := newAPIError(http.StatusUnauthorized, "INVALID_CREDENTIALS", "Tên đăng nhập hoặc mật khẩu không đúng.")
	if err := decodeJSON(r, &input); err != nil {
		return err
	}
	input.Username = strings.ToLower(strings.TrimSpace(input.Username))
	if !accountNamePattern.MatchString(input.Username) || input.Username == adminUsername || len(input.Password) > 72 {
		return invalid
	}

	var account readerAccount
	err := a.collection(accountsCollection).FindOne(r.Context(), bson.M{"_id": input.Username}).Decode(&account)
	if err != nil && !errorsIsNoRows(err) {
		return databaseError(err)
	}
	passwordHash := account.PasswordHash
	if err != nil {
		passwordHash = dummyPasswordHash
	}
	if bcrypt.CompareHashAndPassword(passwordHash, []byte(input.Password)) != nil || err != nil {
		return invalid
	}
	writeJSON(w, http.StatusOK, account)
	return nil
}

func (a *App) accountsRoute(w http.ResponseWriter, r *http.Request) *apiError {
	if readerUsername(r.Context()) != adminUsername {
		return newAPIError(http.StatusForbidden, "FORBIDDEN", "Chỉ admin được quản lý tài khoản.")
	}
	collection := a.collection(accountsCollection)
	if r.Method == http.MethodGet {
		cursor, err := collection.Find(r.Context(), bson.M{}, options.Find().
			SetProjection(bson.M{"_id": 1}).SetSort(bson.M{"_id": 1}))
		if err != nil {
			return databaseError(err)
		}
		accounts := []readerAccount{{Username: adminUsername}}
		var members []readerAccount
		if err := cursor.All(r.Context(), &members); err != nil {
			return databaseError(err)
		}
		writeJSON(w, http.StatusOK, append(accounts, members...))
		return nil
	}

	var input accountCredentials
	if err := decodeJSON(r, &input); err != nil {
		return err
	}
	input.Username = strings.ToLower(strings.TrimSpace(input.Username))
	if !accountNamePattern.MatchString(input.Username) || input.Username == adminUsername {
		return newAPIError(http.StatusBadRequest, "INVALID_USERNAME", "Tên đăng nhập gồm 3–32 ký tự a–z, 0–9, gạch dưới hoặc gạch ngang.")
	}
	if len([]rune(input.Password)) < 10 || len(input.Password) > 72 {
		return newAPIError(http.StatusBadRequest, "INVALID_PASSWORD", "Mật khẩu cần ít nhất 10 ký tự và tối đa 72 byte.")
	}
	passwordHash, err := bcrypt.GenerateFromPassword([]byte(input.Password), bcrypt.DefaultCost)
	if err != nil {
		return newAPIError(http.StatusInternalServerError, "ACCOUNT_ERROR", "Không thể tạo tài khoản.")
	}
	account := readerAccount{Username: input.Username, PasswordHash: passwordHash}
	if _, err := collection.InsertOne(r.Context(), account); mongo.IsDuplicateKeyError(err) {
		return newAPIError(http.StatusConflict, "ACCOUNT_EXISTS", "Tên đăng nhập đã được dùng.")
	} else if err != nil {
		return databaseError(err)
	}
	writeJSON(w, http.StatusCreated, account)
	return nil
}
