package plugin_test

import (
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/all"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/plugin"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// The built-in Lectionaries plugin reads a file from the chosen folder and works out the church calendar. The file
// is made up: each day's one reading is its own name, so the test reads off which day the plugin chose.
func TestLectionariesPlugin(t *testing.T) {
	dir, folder := t.TempDir(), t.TempDir()
	s, err := store.Open(filepath.Join(dir, "library.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { s.Close() })
	g := &exampleRig{t: t, reg: all.Registry(dir, secrets.NewMemory()), env: &command.Env{Store: s}}
	t.Cleanup(g.reg.Close)

	weeks := map[string]string{
		"2026-11-29": "advent-1", "2027-01-03": "christmas-2", "2027-01-10": "epiphany-1",
		"2027-01-31": "epiphany-second-last", "2027-02-07": "epiphany-last", "2027-03-21": "palm-sunday",
		"2027-03-28": "easter-day", "2027-04-05": "annunciation", // March 25 fell in Holy Week
		"2027-05-06": "ascension", "2027-05-23": "trinity", "2027-05-30": "proper-4",
		"2027-11-07": "proper-27 all-saints", "2027-11-21": "proper-29", "2027-12-19": "advent-4",
	}
	days := map[string]any{}
	for _, names := range weeks {
		for _, k := range strings.Fields(names) {
			days[k] = map[string]any{"name": k, "A": []string{"Psalm 1"}, "B": []string{"Psalm 2"}, "C": []string{"Psalm 3"}}
		}
	}
	raw, _ := json.Marshal(map[string]any{"format": "openglossa-lectionary", "calendar": "bcp2019", "name": "Made up", "days": days})
	if err := os.WriteFile(filepath.Join(folder, "made-up.json"), raw, 0o600); err != nil {
		t.Fatal(err)
	}

	g.run("plugin.add_back", map[string]any{"id": "lectionaries"}, nil)
	g.run("plugin.enable", map[string]any{"id": "lectionaries"}, nil)
	path, _ := json.Marshal(folder)
	g.run("plugin.set_setting", map[string]any{"id": "lectionaries", "key": "folder", "value": json.RawMessage(path)}, nil)

	// step runs the menu entry, or answers the form it showed.
	var out plugin.CallOut
	step := func(cmd string, params any) {
		t.Helper()
		out = plugin.CallOut{}
		g.run(cmd, params, &out)
	}
	answer := func(values map[string]any) {
		t.Helper()
		if out.Dialog == nil {
			t.Fatalf("no form: %+v", out)
		}
		step("plugin.reply", map[string]any{"call": out.Call, "dialog": out.Dialog.ID, "values": values})
	}
	for date, want := range weeks {
		step("plugin.invoke", map[string]any{"id": "lectionaries", "handler": "menu", "arg": map[string]any{"id": "find", "where": "work"}})
		answer(map[string]any{"date": date})
		var got []string
		if names := strings.Fields(want); len(names) > 1 { // two services that day: pick between them
			for _, o := range out.Dialog.Spec.Fields[0].Options {
				got = append(got, o.Label)
			}
			answer(map[string]any{"service": "0"})
		} else {
			got = []string{out.Dialog.Spec.Title}
		}
		if !slices.Equal(got, strings.Fields(want)) {
			t.Errorf("%s: %v, want %v", date, got, want)
		}
		// Year B from Advent 2026, C from Advent 2027.
		psalm := "Psalm 2"
		if date > "2027-11-27" {
			psalm = "Psalm 3"
		}
		if l := out.Dialog.Spec.Fields[0].Label; l != psalm {
			t.Errorf("%s: %s, want %s", date, l, psalm)
		}
		step("plugin.reply", map[string]any{"call": out.Call, "dialog": out.Dialog.ID})
	}

	// A date with nothing listed asks again; one with readings starts a sermon dated that day.
	step("plugin.invoke", map[string]any{"id": "lectionaries", "handler": "menu", "arg": map[string]any{"id": "find", "where": "work"}})
	answer(map[string]any{"date": "2027-02-09"})
	if out.Dialog == nil || out.Dialog.Spec.Fields[0].ID != "date" || out.Dialog.Spec.Intro == "" {
		t.Fatalf("%+v", out)
	}
	answer(map[string]any{"date": "2027-03-28"})
	answer(map[string]any{"r0": true})
	var sermons []struct {
		Title      string
		PreachedOn string `json:"preached_on"`
		Passages   []struct{ Display string }
	}
	g.run("document.list", map[string]any{}, &sermons)
	if len(sermons) != 1 || sermons[0].Title != "easter-day" || sermons[0].PreachedOn != "2027-03-28" ||
		len(sermons[0].Passages) != 1 || sermons[0].Passages[0].Display != "Psalms 2" {
		t.Fatalf("%+v %+v", out, sermons)
	}
}
