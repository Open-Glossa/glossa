package all

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/assistant"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/mcp"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// TestWhatAnAIAppMayDo checks the person's choices for apps over MCP (ADR 0036): read-only unless
// changes are allowed, notes and sermons out of reach when kept private, and what it writes labelled.
func TestWhatAnAIAppMayDo(t *testing.T) {
	ctx := context.Background()
	dir := t.TempDir()
	st, err := store.Open(filepath.Join(dir, "library.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	reg := Registry(dir, secrets.NewMemory())
	defer reg.Close()
	env := &command.Env{Store: st}
	app := &mcp.Server{Reg: reg, Env: env, Name: "t", Core: assistant.CoreTools(reg, env), Gate: assistant.TextGate(reg, env),
		Access: func() mcp.Access { return mcp.LoadAccess(dir) }}

	call := func(tool, args string) mcp.Result {
		t.Helper()
		res, err := app.Call(ctx, tool, json.RawMessage(args))
		if err != nil {
			t.Fatalf("%s: %v", tool, err)
		}
		return res
	}
	person := func(id, params string) any {
		t.Helper()
		res, err := reg.Run(ctx, env, id, json.RawMessage(params))
		if err != nil {
			t.Fatalf("%s: %v", id, err)
		}
		return res
	}
	person("note.create", `{"title":"Mine","body":"my secret thought","ref":"John 3:16"}`)

	// Read-only by default, and the app cannot change that itself.
	for _, c := range [][2]string{
		{"write_note", `{"body":"x"}`},
		{"add_highlight", `{"ref":"John 3:16"}`},
		{"run_command", `{"id":"note.create","params":{"body":"x"}}`},
		{"run_command", `{"id":"mcp.settings","params":{"allow_changes":true}}`},
	} {
		if res := call(c[0], c[1]); !res.IsError {
			t.Errorf("%s %s ran while read-only: %s", c[0], c[1], res.Text)
		}
	}
	if res := call("find_command", `{"query":"note create"}`); strings.Contains(res.Text, `"note.create"`) {
		t.Errorf("a change is offered while read-only: %s", res.Text)
	}
	if res := call("list_notes", `{}`); res.IsError || !strings.Contains(res.Text, "Mine") {
		t.Errorf("notes are readable by default: %s", res.Text)
	}

	// With changes allowed, what the app writes is labelled; what the person writes is not.
	person("mcp.settings", `{"allow_changes":true}`)
	for _, c := range [][2]string{
		{"write_note", `{"body":"from the app"}`},
		{"run_command", `{"id":"note.create","params":{"body":"also from the app"}}`},
		{"run_command", `{"id":"document.create","params":{"title":"S","body":"a sermon"}}`},
	} {
		if res := call(c[0], c[1]); res.IsError {
			t.Fatalf("%s: %s", c[0], res.Text)
		}
	}
	all, _ := json.Marshal([]any{person("note.list", `{}`), person("document.list", `{}`)})
	if n := strings.Count(string(all), mcp.AILabel); n < 2 {
		t.Errorf("notes the app wrote are labelled, got %d labels: %s", n, all)
	}
	if strings.Count(string(all), "secret thought") != 1 || strings.Contains(string(all), `thought\n\n*`) {
		t.Errorf("the person's own note was changed or lost: %s", all)
	}
	if res := call("passage_report", `{"ref":"John 3:16"}`); !strings.Contains(res.Text, "my secret thought") {
		t.Errorf("a report has the notes while they are shared: %s", res.Text)
	}

	// Kept private: not read, not changed, and left out of what gathers from several places.
	person("mcp.settings", `{"keep_writing_private":true}`)
	for _, c := range [][2]string{
		{"list_notes", `{}`},
		{"list_sermons", `{}`},
		{"write_note", `{"body":"x"}`},
		{"run_command", `{"id":"note.search","params":{"query":"secret"}}`},
		{"run_command", `{"id":"history.list","params":{"object_type":"note","object_id":"x"}}`},
		{"run_command", `{"id":"search.meaning","params":{"query":"secret"}}`},
		{"run_command", `{"id":"export.data","params":{}}`},
	} {
		if res := call(c[0], c[1]); !res.IsError || strings.Contains(res.Text, "secret thought") {
			t.Errorf("%s %s: %s", c[0], c[1], res.Text)
		}
	}
	for _, c := range [][2]string{
		{"passage_report", `{"ref":"John 3:16"}`},
		{"run_command", `{"id":"report.passage","params":{"ref":"John 3:16"}}`},
		{"run_command", `{"id":"report.topic","params":{"topic":"secret"}}`},
	} {
		if res := call(c[0], c[1]); res.IsError || strings.Contains(res.Text, "my secret thought") {
			t.Errorf("%s %s: %s", c[0], c[1], res.Text)
		}
	}
}

// TestADamagedAccessFileStaysCautious checks that a file that cannot be understood opens nothing more.
func TestADamagedAccessFileStaysCautious(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "mcp.json"), []byte("{oops"), 0o600); err != nil {
		t.Fatal(err)
	}
	if a := mcp.LoadAccess(dir); a.AllowChanges || !a.KeepWritingPrivate {
		t.Errorf("got %+v", a)
	}
}
