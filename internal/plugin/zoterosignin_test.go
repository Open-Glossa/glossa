package plugin

import (
	"context"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

// The Zotero sign-in against a stand-in for zotero.org: the key it hands back is saved as the plugin's key, and Cancel
// saves nothing and is not an error.
func TestZoteroSignIn(t *testing.T) {
	var callback, approve string
	zotero := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		auth := r.Header.Get("Authorization")
		if !strings.HasPrefix(auth, "OAuth ") || !strings.Contains(auth, `oauth_signature="`) {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		switch r.URL.Path {
		case "/oauth/request":
			_, rest, _ := strings.Cut(auth, `oauth_callback="`)
			v, _, _ := strings.Cut(rest, `"`)
			callback, _ = url.QueryUnescape(v)
			w.Write([]byte("oauth_token=temp&oauth_token_secret=tempsecret&oauth_callback_confirmed=true"))
		case "/oauth/access":
			if !strings.Contains(auth, `oauth_verifier="yes"`) {
				w.WriteHeader(http.StatusUnauthorized)
				return
			}
			w.Write([]byte("oauth_token=thekey&oauth_token_secret=thekey&userID=7&username=j"))
		}
	}))
	defer zotero.Close()
	old := zoteroWeb
	zoteroWeb = zotero.URL
	defer func() { zoteroWeb = old }()

	keys, reg := secrets.NewMemory(), command.NewRegistry()
	m := Register(reg, t.TempDir(), keys, BuiltIn())
	defer m.Close()
	env := &command.Env{}
	ctx := context.Background()
	p := IDParams{ID: zoteroID}
	if _, err := m.addBack(ctx, env, p); err != nil {
		t.Fatal(err)
	}
	cancelled := false
	m.OpenBrowser = func(_ context.Context, to string) error {
		approve = to
		if cancelled {
			_, err := m.signInCancel(ctx, env, p)
			return err
		}
		go func() {
			// A stray request with another token is turned away.
			for _, q := range []string{"?oauth_token=other&oauth_verifier=no", "?oauth_token=temp&oauth_verifier=yes"} {
				if res, err := http.Get(callback + q); err == nil {
					res.Body.Close()
				}
			}
		}()
		return nil
	}

	cancelled = true
	out, err := m.signInStart(ctx, env, p)
	if err != nil || out.SignedIn {
		t.Fatalf("cancelled: %+v %v", out, err)
	}
	if _, err := keys.Get(SecretName(zoteroID)); err == nil {
		t.Fatal("a cancelled sign-in saved a key")
	}

	cancelled = false
	out, err = m.signInStart(ctx, env, p)
	if err != nil || !out.SignedIn {
		t.Fatalf("signed in: %+v %v", out, err)
	}
	if got, _ := keys.Get(SecretName(zoteroID)); got != "thekey" {
		t.Fatalf("saved key %q", got)
	}
	u, _ := url.Parse(approve)
	if u.Path != "/oauth/authorize" || u.Query().Get("write_access") != "0" || u.Query().Get("library_access") != "1" {
		t.Fatalf("approval page %s", approve)
	}
}
