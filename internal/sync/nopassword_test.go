package sync

import (
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

// A copy is made without a password unless one is given: a second device joins with nothing typed, sync goes on
// after a restart, and neither kind of copy is ever opened as the other.
func TestSyncWithoutPassword(t *testing.T) {
	setupKDF = fastKDF
	defer func() { setupKDF = DefaultKDF }()
	folder := folderOf(t)
	device := func(name string) *app {
		reg := command.NewRegistry()
		keys := secrets.NewMemory()
		Register(reg, keys, Locations{Plugins: &fakePlugins{installed: map[string]string{"googledrive": folder, "foldersync": ""}}})
		t.Cleanup(reg.Close)
		d := newDev(t, name)
		return &app{t: t, reg: reg, env: &command.Env{Store: d.st}, keys: keys, d: d}
	}
	a := device("Laptop")
	var pv Preview
	if err := a.run("sync.preview", PreviewParams{Plugin: "googledrive"}, &pv); err != nil || !pv.NewFolder {
		t.Fatalf("preview of a new copy without a password = %+v, %v", pv, err)
	}
	var s Status
	if err := a.run("sync.setup", SetupParams{Plugin: "googledrive", Remember: true}, &s); err != nil || !s.NoPassword || !s.Unlocked || s.PasswordSaved {
		t.Fatalf("setup = %+v, %v", s, err)
	}
	a.d.mkNote("N1", "no password needed")
	if err := a.run("sync.now", nil, nil); err != nil {
		t.Fatal(err)
	}
	a.reg.Close() // a restart forgets the engine; nothing has to be typed
	reg := command.NewRegistry()
	Register(reg, a.keys, Locations{Plugins: &fakePlugins{installed: map[string]string{"googledrive": folder, "foldersync": ""}}})
	t.Cleanup(reg.Close)
	a.reg = reg
	if err := a.run("sync.now", nil, nil); err != nil {
		t.Fatalf("sync after a restart: %v", err)
	}

	b := device("Phone")
	if err := b.run("sync.setup", SetupParams{Plugin: "googledrive", Password: password}, nil); code(err) != "no_password" {
		t.Fatalf("a password on an open copy: %v", err)
	}
	var res Result
	if err := b.run("sync.setup", SetupParams{Plugin: "googledrive"}, nil); err != nil {
		t.Fatal(err)
	}
	if err := b.run("sync.now", nil, &res); err != nil || res.Pulled.Created == 0 {
		t.Fatalf("join = %+v, %v", res, err)
	}

	// A protected copy asks for its key, however it is typed back.
	folder = folderOf(t)
	c := device("Desk")
	var k SyncKey
	if err := c.run("sync.new_key", nil, &k); err != nil || len(k.Key) != 29 {
		t.Fatalf("new key = %+v, %v", k, err)
	}
	var st Status
	if err := c.run("sync.setup", SetupParams{Plugin: "googledrive", Password: k.Key, Remember: true}, &st); err != nil || st.NoPassword || !st.KeySaved {
		t.Fatalf("encrypted setup = %+v, %v", st, err)
	}
	var shown SyncKey
	if err := c.run("sync.key", nil, &shown); err != nil || shown != k {
		t.Fatalf("sync.key = %+v, %v", shown, err)
	}
	d := device("Tablet")
	if err := d.run("sync.setup", SetupParams{Plugin: "googledrive"}, nil); code(err) != "password_needed" {
		t.Fatalf("joining a protected copy with no password: %v", err)
	}
	typed := strings.ToLower(strings.ReplaceAll(k.Key, "-", " "))
	if err := d.run("sync.setup", SetupParams{Plugin: "googledrive", Password: typed}, nil); err != nil {
		t.Fatalf("joining with the key typed another way: %v", err)
	}
	// A folder needs no password either.
	e := device("Netbook")
	if err := e.run("sync.setup", SetupParams{Folder: folderOf(t)}, &st); err != nil && code(err) != "plugin_missing" {
		t.Fatalf("a folder without a password: %v", err)
	}
}
