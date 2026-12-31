package plugin_test

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/all"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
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

	var sources struct {
		Sources  []struct{ Key, Name string }
		Problems []string
	}
	g.run("lectionary.sources", map[string]any{}, &sources)
	if len(sources.Sources) != 1 || sources.Sources[0].Name != "Made up" || len(sources.Problems) > 0 {
		t.Fatalf("%+v", sources)
	}
	for date, want := range weeks {
		var w struct {
			Days []struct {
				Date, Name string
				Readings   []struct {
					Text     string
					Passages []struct{ Display string }
				}
			}
		}
		g.run("lectionary.week", map[string]any{"source": sources.Sources[0].Key, "date": date}, &w)
		var got []string
		for _, d := range w.Days {
			if d.Date == date {
				got = append(got, d.Name)
				// Year B from Advent 2026, C from Advent 2027.
				psalm := "Psalms 2"
				if date > "2027-11-27" {
					psalm = "Psalms 3"
				}
				if d.Readings[0].Passages[0].Display != psalm {
					t.Errorf("%s: %+v", date, d.Readings)
				}
			}
		}
		if !slices.Equal(got, strings.Fields(want)) {
			t.Errorf("%s: %v, want %v", date, got, want)
		}
	}
	if _, err := g.reg.Run(context.Background(), g.env, "lectionary.week", []byte(`{"source":"lectionaries:none.json"}`)); err == nil {
		t.Error("a file that is not there gave a week")
	}
}
