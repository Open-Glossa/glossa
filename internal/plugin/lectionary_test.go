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
	if len(sources.Sources) != 9 || sources.Sources[8].Name != "Made up" || !sources.Plans || !sources.Reader || !sources.Sermons {
		t.Fatalf("%+v", sources)
	}
	sundays, offices := []string{sources.Sources[0].Key, sources.Sources[1].Key, sources.Sources[4].Key, sources.Sources[5].Key}, []string{sources.Sources[2].Key, sources.Sources[3].Key}
	orthodox, oldCalendar, key := sources.Sources[6].Key, sources.Sources[7].Key, sources.Sources[8].Key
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

	// Each daily office that comes with the plugin has morning and evening prayer on every date, and each Sunday
	// list has something for every Sunday, with every reading attached to its verses.
	year2027 := func(source string) (prayed map[string]map[string]bool) {
		var l dayList
		g.run("lectionary.days", map[string]any{"source": source, "from": "2027-01-01", "to": "2027-12-31"}, &l)
		prayed = map[string]map[string]bool{}
		for _, d := range l.Days {
			if prayed[d.Date] == nil {
				prayed[d.Date] = map[string]bool{}
			}
			// The evening before a holy day is an extra service.
			for _, hour := range []string{"Morning Prayer", "Evening Prayer"} {
				if strings.HasSuffix(d.Name, hour) && !strings.HasPrefix(d.Name, "The eve") {
					prayed[d.Date][hour] = true
				}
			}
			for _, r := range d.Readings {
				if len(r.Passages) == 0 {
					t.Errorf("%s: %s %s: a reading is not attached", source, d.Date, d.Name)
				}
			}
		}
		return prayed
	}
	for _, source := range offices {
		prayed := year2027(source)
		if len(prayed) != 365 {
			t.Errorf("%s: %d days have prayers", source, len(prayed))
		}
		for date, n := range prayed {
			if len(n) != 2 {
				t.Errorf("%s: %s: %d offices", source, date, len(n))
			}
		}
	}
	for _, source := range sundays {
		kept := year2027(source)
		for d := time.Date(2027, 1, 3, 0, 0, 0, 0, time.UTC); d.Year() == 2027; d = d.AddDate(0, 0, 7) {
			if kept[d.Format("2006-01-02")] == nil {
				t.Errorf("%s: %s: a Sunday with nothing", source, d.Format("2006-01-02"))
			}
		}
	}

	// The Orthodox readings cover every date, and the old calendar keeps Christmas thirteen days later.
	for _, source := range []string{orthodox, oldCalendar} {
		if n := len(year2027(source)); n != 365 {
			t.Errorf("%s: %d days have readings", source, n)
		}
	}
	for source, date := range map[string]string{orthodox: "2027-12-25", oldCalendar: "2027-01-07"} {
		var l dayList
		g.run("lectionary.days", map[string]any{"source": source, "from": date}, &l)
		if len(l.Days) == 0 || !strings.Contains(l.Days[0].Name, "Nativity of Christ") {
			t.Errorf("%s %s: %+v", source, date, l.Days)
		}
	}

	// A switch turned off takes the readings out of that place.
	g.run("plugin.set_setting", map[string]any{"id": "lectionaries", "key": "reader", "value": json.RawMessage("false")}, nil)
	g.run("lectionary.sources", map[string]any{}, &sources)
	if sources.Reader || !sources.Plans {
		t.Fatalf("%+v", sources)
	}
}
