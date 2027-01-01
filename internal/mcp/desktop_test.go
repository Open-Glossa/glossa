package mcp

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

func TestConnectClaudeDesktopKeepsTheRestOfItsSettings(t *testing.T) {
	dir := t.TempDir()
	t.Setenv(desktopEnv, dir)
	file := filepath.Join(dir, desktopConfig)
	if err := os.WriteFile(file, []byte(`{"theme":"dark","mcpServers":{"other":{"command":"x"}}}`), 0o600); err != nil {
		t.Fatal(err)
	}
	st, err := store.Open(filepath.Join(t.TempDir(), "library.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	ctx, env := context.Background(), &command.Env{Store: st}

	got, err := desktopConnect(ctx, env, struct{}{})
	if err != nil || !got.Found || !got.Connected {
		t.Fatalf("%+v %v", got, err)
	}
	read := func() (out struct {
		Theme   string                   `json:"theme"`
		Servers map[string]desktopServer `json:"mcpServers"`
	}) {
		b, _ := os.ReadFile(file)
		if err := json.Unmarshal(b, &out); err != nil {
			t.Fatal(err)
		}
		return
	}
	c := read()
	if c.Theme != "dark" || c.Servers["other"].Command != "x" || c.Servers[desktopEntry].Args[2] != "mcp" {
		t.Fatalf("%+v", c)
	}
	got, err = desktopDisconnect(ctx, env, struct{}{})
	if err != nil || got.Connected {
		t.Fatalf("%+v %v", got, err)
	}
	if c := read(); len(c.Servers) != 1 {
		t.Fatalf("%+v", c)
	}

	// A file that cannot be understood is left as it is.
	if err := os.WriteFile(file, []byte("{oops"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := desktopConnect(ctx, env, struct{}{}); err == nil {
		t.Fatal("rewrote a damaged file")
	}
	if b, _ := os.ReadFile(file); string(b) != "{oops" {
		t.Fatalf("%s", b)
	}
}
