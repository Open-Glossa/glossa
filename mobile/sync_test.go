package mobile

import (
	"encoding/json"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"testing"
)

type phone struct {
	mu     sync.Mutex
	events map[string][]string
	open   func(address string)
}

func (p *phone) Emit(name, data string) {
	p.mu.Lock()
	p.events[name] = append(p.events[name], data)
	p.mu.Unlock()
	if name == "browser:open" && p.open != nil {
		var address string
		if json.Unmarshal([]byte(data), &address) == nil {
			go p.open(address)
		}
	}
}

func (p *phone) got(name string) []string {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.events[name]
}

func startPhone(t *testing.T, p *phone) *Core {
	t.Helper()
	t.Setenv("HOME", t.TempDir())
	t.Setenv("TMPDIR", t.TempDir())
	p.events = map[string][]string{}
	c, err := Start(t.TempDir(), t.TempDir(), "", nil, p)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(c.Close)
	return c
}

// The shell asks for a sync when the app comes and goes; before sync is set up that does nothing but say so.
func TestSyncBeforeSetUp(t *testing.T) {
	p := &phone{}
	c := startPhone(t, p)
	c.Sync()
	got := p.got("sync:done")
	if len(got) == 0 || !strings.Contains(got[len(got)-1], `"not_set_up"`) {
		t.Fatalf("sync:done = %v", got)
	}
}

// A sync plugin's sign-in page is opened by the phone, and Google's answer comes back to the app over 127.0.0.1.
func TestSignInOpensInThePhonesBrowser(t *testing.T) {
	p := &phone{}
	var page *url.URL
	p.open = func(address string) {
		u, err := url.Parse(address)
		if err != nil {
			return
		}
		p.mu.Lock()
		page = u
		p.mu.Unlock()
		// The person says no on Google's page, which ends the sign-in without contacting anyone.
		q := u.Query()
		if res, err := http.Get(q.Get("redirect_uri") + "?error=access_denied&state=" + url.QueryEscape(q.Get("state"))); err == nil {
			res.Body.Close()
		}
	}
	c := startPhone(t, p)
	for _, call := range [][2]string{
		{"plugin.enable", `{"id":"googledrive"}`},
		{"plugin.set_setting", `{"id":"googledrive","key":"clientId","value":"my-client-id"}`},
		{"plugin.set_secret", `{"id":"googledrive","value":"client-secret"}`},
	} {
		if _, err := c.Run(call[0], call[1]); err != nil {
			t.Fatalf("%s: %v", call[0], err)
		}
	}
	out, err := c.Run("plugin.invoke", `{"id":"googledrive","handler":"button","arg":{"id":"signin"}}`)
	p.mu.Lock()
	defer p.mu.Unlock()
	if page == nil || page.Host != "accounts.google.com" || !strings.HasPrefix(page.Query().Get("redirect_uri"), "http://127.0.0.1:") {
		t.Fatalf("the sign-in page was not opened: %v (%s, %v)", page, out, err)
	}
}
