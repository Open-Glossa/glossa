package assistant

import (
	"context"
	"crypto"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"math/big"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"
)

// fakeAccounts stands in for OpenRouter and OpenAI.
type fakeAccounts struct {
	*httptest.Server
	key *rsa.PrivateKey

	mu        sync.Mutex
	nonce     string
	challenge string
	tokens    []url.Values
	bodies    []map[string]any
	revoked   bool
	expired   bool // the first access token is refused
}

func newFakeAccounts(t *testing.T) *fakeAccounts {
	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatal(err)
	}
	f := &fakeAccounts{key: key}
	b64 := base64.RawURLEncoding.EncodeToString
	f.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		defer f.mu.Unlock()
		reply := func(v any) {
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(v)
		}
		switch r.URL.Path {
		case "/or/keys":
			var in map[string]string
			_ = json.NewDecoder(r.Body).Decode(&in)
			if challenge(in["code_verifier"]) != f.challenge || in["code"] != "the-code" {
				w.WriteHeader(http.StatusForbidden)
				return
			}
			reply(map[string]string{"key": "sk-or-signed-in"})
		case "/token":
			_ = r.ParseForm()
			f.tokens = append(f.tokens, r.PostForm)
			n := len(f.tokens)
			out := map[string]any{"access_token": fmt.Sprintf("access-%d", n), "refresh_token": fmt.Sprintf("refresh-%d", n),
				"expires_in": 3600, "scope": chatGPTScopes}
			if r.PostForm.Get("grant_type") == "authorization_code" {
				claims, _ := json.Marshal(map[string]any{"iss": chatGPTIssuer, "aud": "oaiapp_1", "exp": time.Now().Add(time.Hour).Unix(),
					"nonce": f.nonce, "sub": "u1", "email": "reader@example.com"})
				signed := b64([]byte(`{"alg":"RS256","kid":"k1"}`)) + "." + b64(claims)
				sum := sha256.Sum256([]byte(signed))
				sig, _ := rsa.SignPKCS1v15(rand.Reader, f.key, crypto.SHA256, sum[:])
				out["id_token"] = signed + "." + b64(sig)
			}
			reply(out)
		case "/meta":
			reply(map[string]string{"jwks_uri": f.URL + "/jwks", "revocation_endpoint": f.URL + "/revoke"})
		case "/jwks":
			reply(map[string]any{"keys": []map[string]string{{"kty": "RSA", "kid": "k1", "n": b64(f.key.N.Bytes()), "e": b64(big.NewInt(int64(f.key.E)).Bytes())}}})
		case "/revoke":
			f.revoked = true
		case "/v1/models":
			if f.expired && r.Header.Get("Authorization") == "Bearer access-1" {
				w.WriteHeader(http.StatusUnauthorized)
				return
			}
			reply(map[string]any{"models": []map[string]string{{"slug": "gpt-b", "visibility": "list"}, {"slug": "hidden", "visibility": "hide"}}})
		case "/v1/responses":
			var body map[string]any
			_ = json.NewDecoder(r.Body).Decode(&body)
			f.bodies = append(f.bodies, body)
			w.Header().Set("Content-Type", "text/event-stream")
			send := func(s string) { _, _ = io.WriteString(w, "data: "+s+"\n\n") }
			if len(f.bodies) == 1 {
				send(`{"type":"response.output_item.done","item":{"type":"function_call","call_id":"c1","namespace":"openglossa","name":"read_passage","arguments":"{\"ref\":\"Romans 8:1\"}"}}`)
			} else {
				send(`{"type":"response.output_text.delta","delta":"Grace."}`)
			}
			send(`{"type":"response.completed"}`)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	t.Cleanup(f.Close)
	return f
}

// browser plays the person who approves on the sign-in page.
func (f *fakeAccounts) browser(t *testing.T) func(string) error {
	return func(page string) error {
		u, err := url.Parse(page)
		if err != nil {
			return err
		}
		q := u.Query()
		f.mu.Lock()
		f.nonce, f.challenge = q.Get("nonce"), q.Get("code_challenge")
		f.mu.Unlock()
		back := url.Values{"code": {"the-code"}}
		to := q.Get("callback_url")
		if to == "" {
			to = q.Get("redirect_uri")
			back.Set("state", q.Get("state"))
			back.Set("client_id", "oaiapp_1")
		}
		client := &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}
		resp, err := client.Get(to + "?" + back.Encode())
		if err != nil {
			t.Error(err)
			return err
		}
		return resp.Body.Close()
	}
}

func signInRig(t *testing.T) (*rig, *fakeAccounts) {
	f := newFakeAccounts(t)
	client := &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}
	g := newRig(t, nil, WithSignInURLs(SignInURLs{
		OpenRouterAuth: f.URL + "/or/auth", OpenRouterKeys: f.URL + "/or/keys",
		ChatGPTAuthorize: f.URL + "/authorize", ChatGPTToken: f.URL + "/token", ChatGPTMetadata: f.URL + "/meta", ChatGPTAPI: f.URL + "/v1",
	}), func(s *service) { s.http = client })
	g.ctx = WithBrowser(g.ctx, f.browser(t))
	return g, f
}

func TestSignInOpenRouterKeepsTheKey(t *testing.T) {
	g, _ := signInRig(t)
	var st SignIn
	if err := g.run("assistant.signin.start", SignInParams{ID: openRouter}, &st); err != nil || !st.SignedIn {
		t.Fatalf("%+v %v", st, err)
	}
	if k, _ := g.keys.Get(keyName(openRouter)); k != "sk-or-signed-in" {
		t.Fatalf("key %q", k)
	}
	if err := g.run("assistant.signin.end", SignInParams{ID: openRouter}, &st); err != nil || st.SignedIn {
		t.Fatalf("%+v %v", st, err)
	}
}

func TestSignInChatGPTThenChatWithTools(t *testing.T) {
	g, f := signInRig(t)
	var st SignIn
	if err := g.run("assistant.signin.start", SignInParams{ID: chatGPT}, &st); err != nil || !st.SignedIn || st.Account != "reader@example.com" {
		t.Fatalf("%+v %v", st, err)
	}
	f.mu.Lock()
	if got := f.tokens[0]; got.Get("client_id") != "oaiapp_1" || got.Get("client_secret") != "" {
		t.Fatalf("exchange %v", got)
	}
	f.expired = true
	f.mu.Unlock()

	id, model := chatGPT, "gpt-b"
	var cfg Config
	if err := g.run("assistant.config.set", SetParams{Provider: &id, Model: &model, Confirm: true, BaseURL: ptr("http://elsewhere.example")}, &cfg); err != nil {
		t.Fatal(err)
	}
	if !cfg.SignedIn || cfg.BaseURL != "https://api.openai.com/v1" {
		t.Fatalf("config %+v", cfg)
	}
	var models []string
	if err := g.run("assistant.models", ModelsParams{}, &models); err != nil || len(models) != 1 || models[0] != "gpt-b" {
		t.Fatalf("%v %v", models, err) // the refused token was renewed
	}
	var res ChatResult
	if err := g.run("assistant.chat", ChatParams{Message: "What does it say?"}, &res); err != nil || res.Reply != "Grace." {
		t.Fatalf("%+v %v", res, err)
	}
	f.mu.Lock()
	raw, _ := json.Marshal(f.bodies[1])
	f.mu.Unlock()
	for _, want := range []string{`"store":false`, `"type":"function_call_output"`, `"namespace":"openglossa"`, `"instructions":`} {
		if !strings.Contains(string(raw), want) {
			t.Errorf("second request lacks %s: %s", want, raw)
		}
	}
	if err := g.run("assistant.signin.end", SignInParams{ID: chatGPT}, &st); err != nil || st.SignedIn {
		t.Fatalf("%+v %v", st, err)
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if !f.revoked {
		t.Error("signing out did not revoke")
	}
	if c, err := g.keys.Get(chatGPTClient); err != nil || c != "oaiapp_1" {
		t.Errorf("the registration is kept for next time: %q %v", c, err)
	}
}

func TestSignInNeedsTheWindowAndCanBeCancelled(t *testing.T) {
	g, _ := signInRig(t)
	var st SignIn
	g.ctx = context.Background()
	if err := g.run("assistant.signin.start", SignInParams{ID: chatGPT}, &st); err == nil {
		t.Fatal("signed in with no browser")
	}
	opened := make(chan struct{})
	g.ctx = WithBrowser(context.Background(), func(string) error { close(opened); return nil })
	go func() {
		<-opened
		var s SignIn
		_ = g.run("assistant.signin.cancel", SignInParams{ID: chatGPT}, &s)
	}()
	if err := g.run("assistant.signin.start", SignInParams{ID: chatGPT}, &st); err != nil || st.SignedIn {
		t.Fatalf("%+v %v", st, err)
	}
}

func ptr[T any](v T) *T { return &v }
