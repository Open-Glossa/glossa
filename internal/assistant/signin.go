package assistant

import (
	"bytes"
	"context"
	"crypto"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math/big"
	"net"
	"net/http"
	"net/url"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

// Signing in with a button instead of pasting a key, in the person's own browser:
//
//   - OpenRouter (openrouter.ai/docs/guides/overview/auth/oauth): PKCE, no registration. It hands back an
//     ordinary API key, kept where a pasted one is.
//   - ChatGPT (developers.openai.com/siwc/token-sharing-open-source): "Sign in with ChatGPT" for open-source
//     apps that run on the person's computer. OpenGlossa registers itself at the first sign-in and gets a
//     client ID of its own; there is no secret. Requests then count against the person's ChatGPT plan.
//
// Both finish on a listener on this computer only. The access token stays in memory; the keychain keeps the
// refresh token (one keychain entry on Windows is too small for both).

// SignInURLs are the services' addresses, replaced in tests.
type SignInURLs struct {
	OpenRouterAuth, OpenRouterKeys                  string
	ChatGPTAuthorize, ChatGPTToken, ChatGPTMetadata string
	ChatGPTAPI                                      string
}

var defaultSignInURLs = SignInURLs{
	OpenRouterAuth:   "https://openrouter.ai/auth",
	OpenRouterKeys:   "https://openrouter.ai/api/v1/auth/keys",
	ChatGPTAuthorize: "https://auth.openai.com/api/accounts/authorize",
	ChatGPTToken:     "https://auth.openai.com/api/accounts/oauth/token",
	ChatGPTMetadata:  "https://auth.openai.com/.well-known/openid-configuration",
	ChatGPTAPI:       "https://api.openai.com/v1",
}

// WithSignInURLs points the sign-ins at fake services, for tests.
func WithSignInURLs(u SignInURLs) Option { return func(s *service) { s.urls = u } }

type browserKey struct{}

// WithBrowser gives commands run under ctx a way to open the person's web browser. Without it nothing can sign in.
func WithBrowser(ctx context.Context, open func(url string) error) context.Context {
	return context.WithValue(ctx, browserKey{}, open)
}

const (
	chatGPT    = "chatgpt"
	openRouter = "openrouter"

	chatGPTRefresh = "assistant.chatgpt.refresh"
	chatGPTClient  = "assistant.chatgpt.client" // kept after signing out: signing in again reuses it
	chatGPTHost    = "assistant.chatgpt.host"
	chatGPTAccount = "assistant.chatgpt.account"

	chatGPTScopes    = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"
	chatGPTUseScope  = "chatgpt.tokens.use.direct"
	chatGPTIssuer    = "https://auth.openai.com"
	dynamicClientID  = "dynamic_agent_client"
	signInReplyLimit = 1 << 20
)

// SignIn is whether the person is signed in to a service with a button.
type SignIn struct {
	ID       string `json:"id" desc:"chatgpt or openrouter"`
	SignedIn bool   `json:"signedIn"`
	Account  string `json:"account,omitempty" desc:"Who is signed in, when the service says so"`
}

type SignInParams struct {
	ID string `json:"id" required:"true" desc:"chatgpt or openrouter"`
}

func checkSignInID(id string) error {
	if id != chatGPT && id != openRouter {
		return command.Errorf("invalid", "%q is not a service OpenGlossa signs in to. Use chatgpt or openrouter.", id)
	}
	return nil
}

func (s *service) signInState(id string) SignIn {
	st := SignIn{ID: id}
	name := keyName(openRouter)
	if id == chatGPT {
		name = chatGPTRefresh
		st.Account, _ = s.keys.Get(chatGPTAccount)
	}
	_, err := s.keys.Get(name)
	st.SignedIn = err == nil
	if !st.SignedIn {
		st.Account = ""
	}
	return st
}

func (s *service) signInStatus(_ context.Context, _ *command.Env, p SignInParams) (SignIn, error) {
	if err := checkSignInID(p.ID); err != nil {
		return SignIn{}, err
	}
	return s.signInState(p.ID), nil
}

func (s *service) signInStart(ctx context.Context, _ *command.Env, p SignInParams) (SignIn, error) {
	if err := checkSignInID(p.ID); err != nil {
		return SignIn{}, err
	}
	open, _ := ctx.Value(browserKey{}).(func(string) error)
	if open == nil {
		return SignIn{}, command.Errorf("unavailable", "Sign in from the OpenGlossa window: there is no web browser to use here.")
	}
	wait := s.times.signIn
	if wait <= 0 {
		wait = defaultSignIn
	}
	ctx, stop := context.WithTimeout(ctx, wait)
	defer stop()

	// One sign-in per service at a time; assistant.signin.cancel stops it.
	s.auth.mu.Lock()
	if s.auth.running == nil {
		s.auth.running = map[string]context.CancelFunc{}
	}
	if _, busy := s.auth.running[p.ID]; busy {
		s.auth.mu.Unlock()
		return SignIn{}, command.Errorf("unavailable", "A sign-in is already open. Finish it in your browser or cancel it.")
	}
	s.auth.running[p.ID] = stop
	s.auth.mu.Unlock()
	defer func() {
		s.auth.mu.Lock()
		delete(s.auth.running, p.ID)
		s.auth.mu.Unlock()
	}()

	var err error
	if p.ID == openRouter {
		err = s.signInOpenRouter(ctx, open)
	} else {
		err = s.signInChatGPT(ctx, open)
	}
	switch {
	case errors.Is(err, context.Canceled):
		return s.signInState(p.ID), nil
	case errors.Is(err, context.DeadlineExceeded):
		return SignIn{}, command.Errorf("unavailable", "Signing in took too long, so OpenGlossa stopped waiting. Try again.")
	case err != nil:
		return SignIn{}, plainErr(err)
	}
	return s.signInState(p.ID), nil
}

func (s *service) signInCancel(_ context.Context, _ *command.Env, p SignInParams) (SignIn, error) {
	if err := checkSignInID(p.ID); err != nil {
		return SignIn{}, err
	}
	s.auth.mu.Lock()
	if stop := s.auth.running[p.ID]; stop != nil {
		stop()
	}
	s.auth.mu.Unlock()
	return s.signInState(p.ID), nil
}

func (s *service) signOut(ctx context.Context, _ *command.Env, p SignInParams) (SignIn, error) {
	if err := checkSignInID(p.ID); err != nil {
		return SignIn{}, err
	}
	names := []string{keyName(openRouter)}
	if p.ID == chatGPT {
		s.tokens.mu.Lock()
		defer s.tokens.mu.Unlock()
		s.revokeChatGPT(ctx)
		s.tokens.access, s.tokens.expires = "", time.Time{}
		names = []string{chatGPTRefresh, chatGPTAccount}
	}
	for _, n := range names {
		if err := s.keys.Delete(n); err != nil && !errors.Is(err, secrets.ErrNotFound) {
			return SignIn{}, command.Errorf("failed", "could not remove the sign-in from the system keychain: %v", err)
		}
	}
	return s.signInState(p.ID), nil
}

// the browser round trip --------------------------------------------------------------------------

func randomText(n int) string {
	b := make([]byte, n)
	_, _ = rand.Read(b) // never fails (Go 1.24)
	return base64.RawURLEncoding.EncodeToString(b)
}

func challenge(verifier string) string {
	sum := sha256.Sum256([]byte(verifier))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

const signInPage = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>OpenGlossa</title></head><body><p>%s</p></body></html>`

// browserSignIn listens on this computer, opens the page authURL makes for that address and gives the query the
// browser comes back with. Only a request for exactly path counts, and (when state is set) only with that state.
func browserSignIn(ctx context.Context, open func(string) error, host, path, state string, authURL func(redirect string) string) (url.Values, error) {
	ln, err := net.Listen("tcp4", "127.0.0.1:0") // this computer only
	if err != nil {
		return nil, &Error{Kind: "failed", Message: "OpenGlossa could not open a place on this computer to finish signing in."}
	}
	addr := host + ":" + strconv.Itoa(ln.Addr().(*net.TCPAddr).Port)
	got := make(chan url.Values, 1)
	srv := &http.Server{ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 10 * time.Second, WriteTimeout: 10 * time.Second}
	srv.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Header().Set("Content-Security-Policy", "default-src 'none'")
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Referrer-Policy", "no-referrer")
		q := r.URL.Query()
		if r.Host != addr || r.Method != http.MethodGet || r.URL.Path != path || (state != "" && q.Get("state") != state) {
			w.WriteHeader(http.StatusNotFound)
			fmt.Fprintf(w, signInPage, "There is nothing here.")
			return
		}
		text := "You can close this tab and go back to OpenGlossa."
		if q.Get("code") == "" {
			text = "Sign-in did not finish. You can close this tab and go back to OpenGlossa."
		}
		page := fmt.Sprintf(signInPage, text)
		w.Header().Set("Content-Length", strconv.Itoa(len(page)))
		io.WriteString(w, page)
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
		select {
		case got <- q:
		default:
		}
	})
	done := make(chan struct{})
	go func() { defer close(done); _ = srv.Serve(ln) }()
	defer func() { _ = srv.Close(); <-done }()

	if err := open(authURL("http://" + addr + path)); err != nil {
		return nil, &Error{Kind: "failed", Message: "OpenGlossa could not open your web browser."}
	}
	select {
	case <-ctx.Done():
		return nil, ctx.Err()
	case q := <-got:
		if e := q.Get("error"); e == "access_denied" {
			return nil, &Error{Kind: "failed", Message: "You chose not to allow it, so you are not signed in."}
		} else if e != "" || q.Get("code") == "" {
			return nil, &Error{Kind: "failed", Message: "Signing in did not finish. Try again."}
		}
		return q, nil
	}
}

func withQuery(base string, q url.Values) string {
	sep := "?"
	if strings.Contains(base, "?") {
		sep = "&"
	}
	return base + sep + q.Encode()
}

// post sends a form or JSON body and reads a JSON reply into out. It gives the status and, for a failure, the
// service's short error code.
func (s *service) post(ctx context.Context, to, contentType string, body []byte, out any) (int, string, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, to, bytes.NewReader(body))
	if err != nil {
		return 0, "", err
	}
	req.Header.Set("Content-Type", contentType)
	req.Header.Set("Accept", "application/json")
	resp, err := s.client().Do(req)
	if err != nil {
		if ctx.Err() != nil {
			return 0, "", ctx.Err()
		}
		return 0, "", &Error{Kind: "no_connection", Message: "Could not connect to finish signing in. Check your internet connection."}
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, signInReplyLimit))
	if err != nil {
		return resp.StatusCode, "", &Error{Kind: "no_connection", Message: "The connection broke off while signing in."}
	}
	if resp.StatusCode/100 != 2 {
		var e struct {
			Error json.RawMessage `json:"error"`
		}
		_ = json.Unmarshal(raw, &e)
		var code string
		if json.Unmarshal(e.Error, &code) != nil {
			var o struct {
				Code string `json:"code"`
			}
			_ = json.Unmarshal(e.Error, &o)
			code = o.Code
		}
		return resp.StatusCode, code, nil
	}
	if out != nil && len(raw) > 0 {
		if err := json.Unmarshal(raw, out); err != nil {
			return resp.StatusCode, "", &Error{Kind: "failed", Message: "The service answered in a way OpenGlossa does not understand."}
		}
	}
	return resp.StatusCode, "", nil
}

// OpenRouter --------------------------------------------------------------------------------------

func (s *service) signInOpenRouter(ctx context.Context, open func(string) error) error {
	verifier := randomText(48)
	// OpenRouter takes a localhost callback; the random path stands in for a state value.
	q, err := browserSignIn(ctx, open, "localhost", "/callback/"+randomText(16), "", func(redirect string) string {
		return withQuery(s.urls.OpenRouterAuth, url.Values{"callback_url": {redirect}, "code_challenge": {challenge(verifier)},
			"code_challenge_method": {"S256"}, "key_label": {"OpenGlossa"}})
	})
	if err != nil {
		return err
	}
	body, _ := json.Marshal(map[string]string{"code": q.Get("code"), "code_verifier": verifier, "code_challenge_method": "S256"})
	var out struct {
		Key string `json:"key"`
	}
	status, _, err := s.post(ctx, s.urls.OpenRouterKeys, "application/json", body, &out)
	if err != nil {
		return err
	}
	if status/100 != 2 || out.Key == "" {
		return &Error{Kind: "failed", Message: "OpenRouter would not finish the sign-in. Try again, or paste a key."}
	}
	if err := s.keys.Set(keyName(openRouter), out.Key); err != nil {
		return command.Errorf("failed", "could not keep the sign-in in the system keychain: %v", err)
	}
	return nil
}

// ChatGPT -----------------------------------------------------------------------------------------

type chatGPTTokens struct {
	Access  string `json:"access_token"`
	Refresh string `json:"refresh_token"`
	ID      string `json:"id_token"`
	Expires int64  `json:"expires_in"`
	Scope   string `json:"scope"`
}

func (t chatGPTTokens) until() time.Time {
	if t.Expires <= 0 {
		t.Expires = 600
	}
	return time.Now().Add(time.Duration(t.Expires) * time.Second)
}

func (s *service) signInChatGPT(ctx context.Context, open func(string) error) error {
	host, err := s.keys.Get(chatGPTHost)
	if errors.Is(err, secrets.ErrNotFound) {
		b := make([]byte, 16)
		_, _ = rand.Read(b)
		b[6], b[8] = b[6]&0x0f|0x40, b[8]&0x3f|0x80
		host = fmt.Sprintf("urn:uuid:%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:])
		err = s.keys.Set(chatGPTHost, host)
	}
	if err != nil {
		return command.Errorf("failed", "could not use the system keychain: %v", err)
	}
	client, _ := s.keys.Get(chatGPTClient)
	verifier, state, nonce := randomText(48), randomText(24), randomText(24)
	var redirect string
	// The redirect address must say 127.0.0.1, not localhost.
	q, err := browserSignIn(ctx, open, "127.0.0.1", "/auth/callback", state, func(to string) string {
		redirect = to
		v := url.Values{"response_type": {"code"}, "client_id": {client}, "ext_agent_host_id": {host}, "redirect_uri": {to},
			"scope": {chatGPTScopes}, "resource": {s.urls.ChatGPTAPI}, "state": {state}, "nonce": {nonce},
			"code_challenge": {challenge(verifier)}, "code_challenge_method": {"S256"}}
		if client == "" {
			v.Set("client_id", dynamicClientID)
			v.Set("agent_name_hint", "OpenGlossa")
		}
		return withQuery(s.urls.ChatGPTAuthorize, v)
	})
	if err != nil {
		return err
	}
	if id := q.Get("client_id"); id != "" && id != dynamicClientID {
		client = id
	}
	if client == "" {
		return &Error{Kind: "failed", Message: "ChatGPT did not register OpenGlossa. Try again."}
	}
	// Saved before the exchange, so a retry does not register a second time.
	if err := s.keys.Set(chatGPTClient, client); err != nil {
		return command.Errorf("failed", "could not use the system keychain: %v", err)
	}
	form := url.Values{"grant_type": {"authorization_code"}, "client_id": {client}, "code": {q.Get("code")},
		"code_verifier": {verifier}, "redirect_uri": {redirect}, "resource": {s.urls.ChatGPTAPI}}
	var t chatGPTTokens
	status, _, err := s.post(ctx, s.urls.ChatGPTToken, "application/x-www-form-urlencoded", []byte(form.Encode()), &t)
	if err != nil {
		return err
	}
	if status/100 != 2 || t.Access == "" || t.Refresh == "" {
		return &Error{Kind: "failed", Message: "ChatGPT would not finish the sign-in. Try again."}
	}
	account, err := s.checkIDToken(ctx, t.ID, client, nonce)
	if err != nil {
		return err
	}
	scope := t.Scope
	if scope == "" {
		scope = q.Get("scope")
	}
	if !slices.Contains(strings.Fields(scope), chatGPTUseScope) {
		return &Error{Kind: "failed", Message: "ChatGPT did not let OpenGlossa use your plan. It needs ChatGPT Plus or Pro, and your permission on the sign-in page."}
	}
	s.tokens.mu.Lock()
	defer s.tokens.mu.Unlock()
	if err := s.keys.Set(chatGPTRefresh, t.Refresh); err != nil {
		return command.Errorf("failed", "could not keep the sign-in in the system keychain: %v", err)
	}
	_ = s.keys.Set(chatGPTAccount, account)
	s.tokens.access, s.tokens.expires = t.Access, t.until()
	return nil
}

type providerMetadata struct {
	JWKS       string `json:"jwks_uri"`
	Revocation string `json:"revocation_endpoint"`
}

func (s *service) getJSON(ctx context.Context, from string, out any) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, from, nil)
	if err != nil {
		return err
	}
	resp, err := s.client().Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("status %d", resp.StatusCode)
	}
	return json.NewDecoder(io.LimitReader(resp.Body, signInReplyLimit)).Decode(out)
}

// checkIDToken verifies who signed in: the token's signature against OpenAI's published keys, its issuer,
// audience, expiry and nonce. It gives the account's email address, or nothing when the token has none.
func (s *service) checkIDToken(ctx context.Context, token, client, nonce string) (string, error) {
	bad := &Error{Kind: "failed", Message: "OpenGlossa could not check who ChatGPT says signed in, so it did not sign you in."}
	parts := strings.Split(token, ".")
	if len(parts) != 3 {
		return "", bad
	}
	var head struct {
		Alg string `json:"alg"`
		Kid string `json:"kid"`
	}
	var claims struct {
		Iss   string          `json:"iss"`
		Aud   json.RawMessage `json:"aud"`
		Exp   int64           `json:"exp"`
		Nonce string          `json:"nonce"`
		Sub   string          `json:"sub"`
		Email string          `json:"email"`
	}
	for i, into := range []any{&head, &claims} {
		raw, err := base64.RawURLEncoding.DecodeString(parts[i])
		if err != nil || json.Unmarshal(raw, into) != nil {
			return "", bad
		}
	}
	sig, err := base64.RawURLEncoding.DecodeString(parts[2])
	if err != nil || head.Alg != "RS256" {
		return "", bad
	}
	var meta providerMetadata
	var set struct {
		Keys []struct{ Kty, Kid, N, E string } `json:"keys"`
	}
	if s.getJSON(ctx, s.urls.ChatGPTMetadata, &meta) != nil || s.getJSON(ctx, meta.JWKS, &set) != nil {
		return "", bad
	}
	sum := sha256.Sum256([]byte(parts[0] + "." + parts[1]))
	signed := false
	for _, k := range set.Keys {
		n, err1 := base64.RawURLEncoding.DecodeString(k.N)
		e, err2 := base64.RawURLEncoding.DecodeString(k.E)
		if k.Kty != "RSA" || (head.Kid != "" && k.Kid != head.Kid) || err1 != nil || err2 != nil {
			continue
		}
		pub := &rsa.PublicKey{N: new(big.Int).SetBytes(n), E: int(new(big.Int).SetBytes(e).Int64())}
		if rsa.VerifyPKCS1v15(pub, crypto.SHA256, sum[:], sig) == nil {
			signed = true
			break
		}
	}
	var one string
	var many []string
	if json.Unmarshal(claims.Aud, &one) == nil {
		many = []string{one}
	} else {
		_ = json.Unmarshal(claims.Aud, &many)
	}
	if !signed || claims.Iss != chatGPTIssuer || !slices.Contains(many, client) || claims.Exp < time.Now().Add(-time.Minute).Unix() ||
		claims.Nonce != nonce || claims.Sub == "" {
		return "", bad
	}
	return claims.Email, nil
}

var errSignedOut = &Error{Kind: "bad_key", Message: "Sign in to ChatGPT again in Settings → Assistant."}

// chatGPTAccess gives the access token, getting a new one when it has run out or when stale is the one a
// request was just refused with. The refresh token changes each time, so only one refresh runs at once.
func (s *service) chatGPTAccess(ctx context.Context, stale string) (string, error) {
	s.tokens.mu.Lock()
	defer s.tokens.mu.Unlock()
	if s.tokens.access != "" && s.tokens.access != stale && time.Until(s.tokens.expires) > time.Minute {
		return s.tokens.access, nil
	}
	refresh, err := s.keys.Get(chatGPTRefresh)
	if err != nil {
		return "", errSignedOut
	}
	client, err := s.keys.Get(chatGPTClient)
	if err != nil {
		return "", errSignedOut
	}
	form := url.Values{"grant_type": {"refresh_token"}, "refresh_token": {refresh}, "client_id": {client}, "resource": {s.urls.ChatGPTAPI}}
	var t chatGPTTokens
	status, code, err := s.post(ctx, s.urls.ChatGPTToken, "application/x-www-form-urlencoded", []byte(form.Encode()), &t)
	if err != nil {
		return "", err
	}
	switch code {
	case "invalid_grant", "invalid_refresh_token", "token_expired", "refresh_token_expired", "refresh_token_invalidated", "refresh_token_reused":
		s.tokens.access = ""
		_ = s.keys.Delete(chatGPTRefresh)
		return "", errSignedOut
	}
	if status/100 != 2 || t.Access == "" {
		return "", &Error{Kind: "failed", Message: "ChatGPT could not renew the sign-in just now. Try again."}
	}
	if t.Refresh != "" {
		if err := s.keys.Set(chatGPTRefresh, t.Refresh); err != nil {
			return "", command.Errorf("failed", "could not keep the sign-in in the system keychain: %v", err)
		}
	}
	s.tokens.access, s.tokens.expires = t.Access, t.until()
	return t.Access, nil
}

// revokeChatGPT asks OpenAI to end the sign-in, best effort. The caller holds tokens.mu.
func (s *service) revokeChatGPT(ctx context.Context) {
	refresh, err1 := s.keys.Get(chatGPTRefresh)
	client, err2 := s.keys.Get(chatGPTClient)
	if err1 != nil || err2 != nil {
		return
	}
	ctx, stop := context.WithTimeout(ctx, 10*time.Second)
	defer stop()
	var meta providerMetadata
	if s.getJSON(ctx, s.urls.ChatGPTMetadata, &meta) != nil || meta.Revocation == "" {
		return
	}
	form := url.Values{"token": {refresh}, "token_type_hint": {"refresh_token"}, "client_id": {client}}
	_, _, _ = s.post(ctx, meta.Revocation, "application/x-www-form-urlencoded", []byte(form.Encode()), nil)
}
