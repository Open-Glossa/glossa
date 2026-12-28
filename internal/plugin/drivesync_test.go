package plugin

import (
	"context"
	"encoding/json"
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
	d.run("plugin.set_setting", map[string]any{"id": "googledrive", "key": "clientId", "value": "my-client-id"}, nil)
	d.run("plugin.set_secret", map[string]string{"id": "googledrive", "value": "client-secret-xyz"}, nil)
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
