package plugin_test

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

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
		Sources                []struct{ Key, Name string }
		Plans, Reader, Sermons bool
		Problems               []string
	}
	g.run("lectionary.sources", map[string]any{}, &sources)
	if len(sources.Sources) != 3 || sources.Sources[2].Name != "Made up" || !sources.Plans || !sources.Reader || !sources.Sermons {
		t.Fatalf("%+v", sources)
	}
	sundays, office, key := sources.Sources[0].Key, sources.Sources[1].Key, sources.Sources[2].Key
	type dayList struct {
		Days []struct {
			Date, Name string
			Readings   []struct {
				Passages []struct{ Display string }
			}
		}
	}
	for date, want := range weeks {
		var w dayList
		g.run("lectionary.days", map[string]any{"source": key, "from": date}, &w)
		var got []string
		// Year B from Advent 2026, C from Advent 2027.
		psalm := "Psalms 2"
		if date > "2027-11-27" {
			psalm = "Psalms 3"
		}
		for _, d := range w.Days {
			got = append(got, d.Name)
			if d.Readings[0].Passages[0].Display != psalm {
				t.Errorf("%s: %+v", date, d.Readings)
			}
		}
		if !slices.Equal(got, strings.Fields(want)) {
			t.Errorf("%s: %v, want %v", date, got, want)
		}
	}

	// A lectionary followed as a plan keeps each reading on its date, and is never rescheduled.
	var year dayList
	g.run("lectionary.days", map[string]any{"source": key, "from": "2027-01-01", "to": "2027-03-31"}, &year)
	var manual []map[string]any
	for _, d := range year.Days {
		manual = append(manual, map[string]any{"date": d.Date, "refs": []string{d.Readings[0].Passages[0].Display}})
	}
	var plan struct{ ID, Template, Finish string }
	g.run("plan.create", map[string]any{"name": "Made up", "manual": manual}, &plan)
	var planned []struct{ Date string }
	g.run("plan.days", map[string]any{"plan_id": plan.ID}, &planned)
	if plan.Template != "dated" || len(planned) != len(year.Days) || planned[0].Date != year.Days[0].Date ||
		planned[len(planned)-1].Date != year.Days[len(year.Days)-1].Date {
		t.Fatalf("%+v %+v", plan, planned)
	}
	if _, err := g.reg.Run(context.Background(), g.env, "plan.reschedule", []byte(`{"plan_id":"`+plan.ID+`"}`)); err == nil {
		t.Error("a plan on set dates was rescheduled")
	}

	// The daily office that comes with the plugin has morning and evening prayer on every date, with every
	// reading attached to its verses.
	var daily dayList
	g.run("lectionary.days", map[string]any{"source": office, "from": "2027-01-01", "to": "2027-12-31"}, &daily)
	prayed := map[string]int{}
	for _, d := range daily.Days {
		if strings.HasSuffix(d.Name, "Morning Prayer") || strings.HasSuffix(d.Name, "Evening Prayer") {
			prayed[d.Date]++
		}
		for _, r := range d.Readings {
			if len(r.Passages) == 0 {
				t.Errorf("%s %s: a reading is not attached", d.Date, d.Name)
			}
		}
	}
	if len(prayed) != 365 {
		t.Errorf("%d days have prayers", len(prayed))
	}
	for date, n := range prayed {
		if n != 2 {
			t.Errorf("%s: %d offices", date, n)
		}
	}

	// The 1928 list that comes with it has an Epistle and a Gospel for every Sunday.
	var old dayList
	g.run("lectionary.days", map[string]any{"source": sundays, "from": "2027-01-01", "to": "2027-12-31"}, &old)
	kept := map[string]bool{}
	for _, d := range old.Days {
		kept[d.Date] = true
		for _, r := range d.Readings {
			if len(r.Passages) == 0 {
				t.Errorf("%s %s: a reading is not attached", d.Date, d.Name)
			}
		}
	}
	for d := time.Date(2027, 1, 3, 0, 0, 0, 0, time.UTC); d.Year() == 2027; d = d.AddDate(0, 0, 7) {
		if !kept[d.Format("2006-01-02")] {
			t.Errorf("%s: a Sunday with nothing", d.Format("2006-01-02"))
		}
	}

	// A switch turned off takes the readings out of that place.
	g.run("plugin.set_setting", map[string]any{"id": "lectionaries", "key": "reader", "value": json.RawMessage("false")}, nil)
	g.run("lectionary.sources", map[string]any{}, &sources)
	if sources.Reader || !sources.Plans {
		t.Fatalf("%+v", sources)
	}
}
