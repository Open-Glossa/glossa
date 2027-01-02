package plugin

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
)

// "Sign in with Zotero": Zotero's OAuth 1.0a flow (https://www.zotero.org/support/dev/web_api/v3/oauth), run by
// OpenGlossa so nobody has to make a key by hand. What Zotero hands back at the end is an ordinary API key, limited here
// to reading the person's own library, and it is saved as the Zotero plugin's key: the plugin cannot tell it from a
// pasted one. Requests are signed in the Rust core (core/src/oauth1.rs).

const (
	zoteroID = "zotero"
	// The app registered with Zotero. A program that runs on the person's computer cannot keep its secret (RFC 8252
	// §8.5): it says which program asks, and the person still approves on zotero.org before any key exists.
	zoteroClientKey    = "4cd4a949f70d8b277d1a"
	zoteroClientSecret = "11b5c5afe028abe90b74"
	zoteroCallback     = "/callback"
	zoteroNotFinished  = "Zotero didn't finish signing in. Try again, or paste a key."
)

// zoteroWeb is Zotero's site; tests point it at a stand-in.
var zoteroWeb = "https://www.zotero.org"

// ZoteroSignInOut says whether the sign-in saved a key, and gives the plugin's card as it now is.
type ZoteroSignInOut struct {
	SignedIn bool    `json:"signed_in" desc:"False when the sign-in was cancelled"`
	Card     CardOut `json:"card"`
}

type signInRun struct {
	mu     sync.Mutex
	cancel context.CancelFunc
}

func (m *Manager) signInStart(ctx context.Context, env *command.Env, p IDParams) (ZoteroSignInOut, error) {
	var out ZoteroSignInOut
	if p.ID != zoteroID {
		return out, command.Errorf("bad_params", "only the Zotero plugin signs in this way")
	}
	if _, err := m.load(p.ID); err != nil {
		return out, err
	}
	if m.OpenBrowser == nil {
		return out, command.Errorf("unavailable", "Sign in from the OpenGlossa window: there is no web browser to use here.")
	}
	ctx, stop := context.WithTimeout(ctx, 5*time.Minute)
	defer stop()
	m.zotero.mu.Lock()
	if m.zotero.cancel != nil {
		m.zotero.mu.Unlock()
		return out, command.Errorf("unavailable", "A sign-in is already open. Finish it in your browser or cancel it.")
	}
	m.zotero.cancel = stop
	m.zotero.mu.Unlock()
	defer func() {
		m.zotero.mu.Lock()
		m.zotero.cancel = nil
		m.zotero.mu.Unlock()
	}()

	key, err := m.zoteroKey(ctx)
	switch {
	case errors.Is(ctx.Err(), context.Canceled): // Cancel: nothing to say
	case errors.Is(ctx.Err(), context.DeadlineExceeded):
		return out, command.Errorf("unavailable", "%s", zoteroNotFinished)
	case err != nil:
		return out, command.Errorf("failed", "%s", zoteroNotFinished)
	default:
		if err := m.secrets.Set(SecretName(p.ID), key); err != nil {
			return out, command.Errorf("failed", "could not save to the system keychain: %v", err)
		}
		m.invalidate(p.ID)
		out.SignedIn = true
	}
	out.Card, err = m.card(context.WithoutCancel(ctx), env, p)
	return out, err
}

func (m *Manager) signInCancel(ctx context.Context, env *command.Env, p IDParams) (CardOut, error) {
	m.zotero.mu.Lock()
	if m.zotero.cancel != nil && p.ID == zoteroID {
		m.zotero.cancel()
	}
	m.zotero.mu.Unlock()
	return m.card(ctx, env, p)
}

// zoteroKey runs the three steps: a temporary token, the person's approval in the browser, and the key.
func (m *Manager) zoteroKey(ctx context.Context) (string, error) {
	ln, err := net.Listen("tcp4", "127.0.0.1:0") // this computer only
	if err != nil {
		return "", err
	}
	addr := "127.0.0.1:" + strconv.Itoa(ln.Addr().(*net.TCPAddr).Port)
	var token string // set before the browser is opened
	var mu sync.Mutex
	verifiers := make(chan string, 1)
	srv := &http.Server{ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 10 * time.Second, WriteTimeout: 10 * time.Second}
	srv.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Header().Set("Content-Security-Policy", "default-src 'none'")
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Referrer-Policy", "no-referrer")
		mu.Lock()
		want := token
		mu.Unlock()
		q := r.URL.Query()
		// Only the answer to the token this sign-in asked for counts.
		if r.Host != addr || r.Method != http.MethodGet || r.URL.Path != zoteroCallback || want == "" || q.Get("oauth_token") != want {
			w.WriteHeader(http.StatusNotFound)
			fmt.Fprintf(w, donePage, "There is nothing here.")
			return
		}
		text := "You can close this tab and go back to OpenGlossa."
		if q.Get("oauth_verifier") == "" {
			text = "Sign-in did not finish. You can close this tab and go back to OpenGlossa."
		}
		fmt.Fprintf(w, donePage, text)
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
		select {
		case verifiers <- q.Get("oauth_verifier"):
		default:
		}
	})
	done := make(chan struct{})
	go func() { defer close(done); _ = srv.Serve(ln) }()
	defer func() { _ = srv.Close(); <-done }()

	temp, err := zoteroPost(ctx, "/oauth/request", map[string]string{"oauth_callback": "http://" + addr + zoteroCallback}, "")
	if err != nil {
		return "", err
	}
	secret := temp.Get("oauth_token_secret")
	mu.Lock()
	token = temp.Get("oauth_token")
	mu.Unlock()
	if token == "" || secret == "" {
		return "", errors.New("zotero sent no token")
	}
	// Read the person's own library, and nothing else.
	page := url.Values{"oauth_token": {token}, "name": {"OpenGlossa"}, "library_access": {"1"}, "notes_access": {"0"},
		"write_access": {"0"}, "all_groups": {"none"}}
	if err := m.OpenBrowser(ctx, zoteroWeb+"/oauth/authorize?"+page.Encode()); err != nil {
		return "", err
	}
	var verifier string
	select {
	case <-ctx.Done():
		return "", ctx.Err()
	case verifier = <-verifiers:
	}
	if verifier == "" {
		return "", errors.New("zotero sent no verifier")
	}
	got, err := zoteroPost(ctx, "/oauth/access", map[string]string{"oauth_token": token, "oauth_verifier": verifier}, secret)
	if err != nil {
		return "", err
	}
	// The key is the access token's secret.
	key := strings.TrimSpace(got.Get("oauth_token_secret"))
	if key == "" || len(key) > 4096 {
		return "", errors.New("zotero sent no key")
	}
	return key, nil
}

// zoteroPost sends one signed request and reads the form-encoded answer.
func zoteroPost(ctx context.Context, path string, oauth map[string]string, tokenSecret string) (url.Values, error) {
	to := zoteroWeb + path
	oauth["oauth_consumer_key"] = zoteroClientKey
	nonce, err := randomToken(24)
	if err != nil {
		return nil, err
	}
	oauth["oauth_nonce"] = nonce
	oauth["oauth_signature_method"] = "HMAC-SHA1"
	oauth["oauth_timestamp"] = strconv.FormatInt(time.Now().Unix(), 10)
	oauth["oauth_version"] = "1.0"
	var signed struct {
		Authorization string `json:"authorization"`
	}
	if err := corecmd.Pure("oauth1.sign", map[string]any{"method": http.MethodPost, "url": to, "oauth": oauth,
		"consumer_secret": zoteroClientSecret, "token_secret": tokenSecret}, &signed); err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, to, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Authorization", signed.Authorization)
	req.Header.Set("User-Agent", "OpenGlossa")
	// A redirect would carry the signed header somewhere else.
	client := &http.Client{CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
	if err != nil {
		return nil, err
	}
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("zotero.org said %d", resp.StatusCode)
	}
	return url.ParseQuery(string(raw))
}
