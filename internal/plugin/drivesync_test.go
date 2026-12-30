package plugin

import (
	"context"
	"encoding/json"
	"io/fs"
	"net/http"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	foldersync "github.com/Perlsowisdom/glossa/internal/sync"
)

// driveDevice is a whole device: its own library, password store and plugin host, set up as the app sets them up.
type driveDevice struct {
	t   *testing.T
	reg *command.Registry
	env *command.Env
}

func (d *driveDevice) run(id string, params, out any) {
	d.t.Helper()
	var raw json.RawMessage
	if params != nil {
		raw, _ = json.Marshal(params)
	}
	res, err := d.reg.Run(context.Background(), d.env, id, raw)
	if err != nil {
		d.t.Fatalf("%s: %v", id, err)
	}
	if out != nil {
		b, _ := json.Marshal(res)
		if err := json.Unmarshal(b, out); err != nil {
			d.t.Fatalf("%s: %v", id, err)
		}
	}
}

// signedIn makes a device with Google Drive sync turned on and signed in to the fake account.
func signedInDevice(t *testing.T, net NetConfig, p *fakeProvider) *driveDevice {
	t.Helper()
	keys, reg := secrets.NewMemory(), command.NewRegistry()
	core.Register(reg)
	m := Register(reg, t.TempDir(), keys, BuiltIn())
	foldersync.Register(reg, keys, foldersync.Locations{BooksDir: t.TempDir(), ModulesDir: t.TempDir(), Plugins: m})
	t.Cleanup(reg.Close)
	b := &browser{}
	b.act = func(b *browser, u *url.URL) {
		p.mu.Lock()
		p.challenge = u.Query().Get("code_challenge")
		p.mu.Unlock()
		b.allow(u)
	}
	m.Net, m.OpenBrowser = net, b.open
	d := &driveDevice{t: t, reg: reg, env: &command.Env{Store: openStore(t)}}
	d.run("plugin.enable", map[string]string{"id": "googledrive"}, nil)
	if GoogleClientID == "" { // without OpenGlossa's own client the person pastes theirs
		d.run("plugin.set_setting", map[string]any{"id": "googledrive", "key": "clientId", "value": "my-client-id"}, nil)
		d.run("plugin.set_secret", map[string]string{"id": "googledrive", "value": "client-secret-xyz"}, nil)
	}
	var out CallOut
	d.run("plugin.invoke", InvokeParams{ID: "googledrive", Handler: "button", Arg: map[string]any{"id": "signin"}}, &out)
	if !out.Done {
		t.Fatalf("sign-in did not finish: %+v", out)
	}
	return d
}

// A computer and a phone keep the same notes through Google Drive, with no folder on either: what one writes, the other gets.
func TestTwoDevicesSyncThroughGoogleDrive(t *testing.T) {
	p, drive := &fakeProvider{}, newFakeDrive()
	mux := http.NewServeMux()
	mux.Handle("/token", p.handler())
	mux.Handle("/revoke", p.handler())
	// Both devices are signed in to the one account. The fake provider only remembers its newest token, so any bearer is let in
	// here; TestGoogleDrive* check that requests are signed.
	files := drive.handler()
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		if !strings.HasPrefix(r.Header.Get("Authorization"), "Bearer ") {
			w.WriteHeader(401)
			return
		}
		files.ServeHTTP(w, r)
	})
	net, _ := fakeWeb(t, mux)
	net.MaxResponse = 8 << 20
	net.Sleep = func(context.Context, time.Duration) error { return nil }

	const password = "a long enough sync password"
	pc, phone := signedInDevice(t, net, p), signedInDevice(t, net, p)

	note := func(d *driveDevice, title string) {
		d.run("note.create", core.NoteCreateParams{Title: title, Body: "body of " + title}, nil)
	}
	titles := func(d *driveDevice) string {
		var out []core.Note
		d.run("note.list", map[string]any{}, &out)
		var s []string
		for _, n := range out {
			s = append(s, n.Title)
		}
		return strings.Join(s, ",")
	}

	note(pc, "from the computer")
	var pv foldersync.Preview
	pc.run("sync.preview", foldersync.PreviewParams{Plugin: "googledrive", Password: password}, &pv)
	if !pv.NewFolder {
		t.Fatalf("an empty Drive should be new: %+v", pv)
	}
	var st foldersync.Status
	pc.run("sync.setup", foldersync.SetupParams{Plugin: "googledrive", Password: password, DeviceName: "PC"}, &st)
	if !st.Configured || st.Transport != "googledrive" || st.Folder != "Google Drive sync" || st.FolderError != "" {
		t.Fatalf("status = %+v", st)
	}
	pc.run("sync.now", nil, nil)

	note(phone, "from the phone")
	pv = foldersync.Preview{}
	phone.run("sync.preview", foldersync.PreviewParams{Plugin: "googledrive", Password: password}, &pv)
	if pv.NewFolder {
		t.Fatal("the phone should join what the computer made")
	}
	phone.run("sync.setup", foldersync.SetupParams{Plugin: "googledrive", Password: password, DeviceName: "Phone"}, nil)
	phone.run("sync.now", nil, nil)

	var auto foldersync.AutoResult
	pc.run("sync.auto", nil, &auto)
	if !auto.Ran {
		t.Fatalf("the computer's automatic sync did not run: %+v", auto)
	}
	for name, d := range map[string]*driveDevice{"computer": pc, "phone": phone} {
		got := titles(d)
		if !strings.Contains(got, "from the computer") || !strings.Contains(got, "from the phone") {
			t.Fatalf("%s has %q", name, got)
		}
	}
}

// A build with OpenGlossa's own Google client signs in with one button: nothing to paste, and the card asks for nothing.
func TestOneButtonGoogleSignIn(t *testing.T) {
	GoogleClientID, GoogleClientSecret = "openglossa-client", "openglossa-secret"
	t.Cleanup(func() { GoogleClientID, GoogleClientSecret = "", "" })
	p := &fakeProvider{}
	mux := http.NewServeMux()
	mux.Handle("/token", p.handler())
	net, _ := fakeWeb(t, mux)
	d := signedInDevice(t, net, p)

	p.mu.Lock()
	form := p.tokenForms[len(p.tokenForms)-1]
	p.mu.Unlock()
	if form.Get("client_id") != "openglossa-client" || form.Get("client_secret") != "openglossa-secret" {
		t.Fatalf("signed in as %q with %q", form.Get("client_id"), form.Get("client_secret"))
	}
	var card CardOut
	d.run("plugin.card", map[string]string{"id": "googledrive"}, &card)
	if len(card.Fields) != 0 {
		t.Fatalf("fields to fill in: %+v", card.Fields)
	}
	for _, b := range card.Buttons {
		if b.ID == "guide" {
			t.Fatal("the guide to making your own client is still offered")
		}
	}
	if len(card.Status) == 0 || card.Status[0].Tone != "ok" {
		t.Fatalf("status = %+v", card.Status)
	}
}

// Only the Google Drive sync that comes with OpenGlossa, signing in at Google for its own files, gets the shared client.
func TestSharedClientIsForTheIncludedDrivePluginOnly(t *testing.T) {
	GoogleClientID = "openglossa-client"
	t.Cleanup(func() { GoogleClientID = "" })
	b, _ := fs.ReadFile(BuiltIn(), "googledrive/plugin.json")
	m, err := ParseManifest(b)
	if err != nil {
		t.Fatal(err)
	}
	if sharedClient(entry{Manifest: m, State: installState{BuiltIn: true}}) == nil {
		t.Fatal("the included plugin should get it")
	}
	if sharedClient(entry{Manifest: m}) != nil {
		t.Fatal("a plugin that did not come with OpenGlossa must not")
	}
	for name, change := range map[string]func(*Manifest, *OAuthDecl){
		"another id":      func(m *Manifest, _ *OAuthDecl) { m.ID = "other" },
		"another sign-in": func(_ *Manifest, d *OAuthDecl) { d.TokenURL = "https://example.com/token" },
		"more than files": func(_ *Manifest, d *OAuthDecl) { d.Scopes = []string{"https://www.googleapis.com/auth/drive"} },
	} {
		changed, decl := m, *m.OAuth
		change(&changed, &decl)
		changed.OAuth = &decl
		if sharedClient(entry{Manifest: changed, State: installState{BuiltIn: true}}) != nil {
			t.Fatalf("%s must not get it", name)
		}
	}
}
