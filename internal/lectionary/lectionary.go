// Package lectionary gives the appointed readings that plugins supply (see Provider). OpenGlossa has no
// lectionary of its own: it asks a plugin for the days and reads the passages each reading names.
package lectionary

import (
	"context"
	"encoding/json"
	"log/slog"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Provider is a plugin that gives readings. The plugin host supplies them (see SetProviders).
type Provider interface {
	ID() string
	Name() string
	// Call asks the plugin one question (see the lectionary handler in docs/glossa.d.ts) and returns its answer as JSON.
	Call(ctx context.Context, env *command.Env, call any) (json.RawMessage, error)
}

// Providers lists the providers that are on now.
type Providers func(ctx context.Context, env *command.Env) []Provider

var (
	provMu sync.Mutex
	provs  = map[*command.Registry]Providers{}
)

// SetProviders says where a registry's lectionary commands find the plugins that give readings.
func SetProviders(r *command.Registry, p Providers) {
	provMu.Lock()
	provs[r] = p
	provMu.Unlock()
	r.OnClose(func() {
		provMu.Lock()
		delete(provs, r)
		provMu.Unlock()
	})
}

func providers(ctx context.Context, env *command.Env, r *command.Registry) []Provider {
	provMu.Lock()
	p := provs[r]
	provMu.Unlock()
	if p == nil {
		return nil
	}
	return p(ctx, env)
}

// Limits on what one plugin may send.
const (
	maxSources = 200
	maxDays    = 1600 // more than a year of a daily office with three services
	maxPerDay  = 40
	maxText    = 160
)

// Source is one lectionary a plugin offers. Key is what lectionary.days takes as source: "plugin:id".
type Source struct {
	Key  string `json:"key"`
	Name string `json:"name"`
}

// Sources lists the lectionaries to choose from, and where the person wants them shown.
type Sources struct {
	On       bool     `json:"on" desc:"True when a plugin that gives readings is on"`
	Sources  []Source `json:"sources"`
	Plans    bool     `json:"plans" desc:"Offer them as reading plans"`
	Reader   bool     `json:"reader" desc:"Mark the appointed verses where the Bible is read"`
	Sermons  bool     `json:"sermons" desc:"Offer their readings when writing a sermon"`
	Problems []string `json:"problems,omitempty" desc:"What a plugin said when it could not list its lectionaries"`
}

// Reading is one appointed reading.
type Reading struct {
	Text     string           `json:"text" desc:"As the lectionary gives it"`
	Passages []core.RefResult `json:"passages,omitempty" desc:"The verses it names (the first choice where there are several)"`
}

// Day is one service's readings on a date. A date with several services has several.
type Day struct {
	Date     string    `json:"date"`
	Name     string    `json:"name"`
	Readings []Reading `json:"readings"`
}

// Days is the readings of one lectionary between two dates.
type Days struct {
	Source string `json:"source"`
	Days   []Day  `json:"days"`
}

// DaysParams asks for the days of one lectionary.
type DaysParams struct {
	Source string `json:"source" required:"true" desc:"The lectionary's key, from lectionary.sources"`
	From   string `json:"from,omitempty" desc:"First date, YYYY-MM-DD; default today"`
	To     string `json:"to,omitempty" desc:"Last date; default the first one. At most a year after it"`
}

type sourcesCall struct {
	Type string `json:"type"`
}

type daysCall struct {
	Type   string `json:"type"`
	Source string `json:"source"`
	From   string `json:"from"`
	To     string `json:"to"`
}

type service struct {
	r     *command.Registry
	today func() string
}

// Register adds the lectionary commands.
func Register(r *command.Registry) {
	s := &service{r: r, today: func() string { return time.Now().Format("2006-01-02") }}
	r.Add(
		command.Define("lectionary.sources", "List the lectionaries that the plugins that are on offer.", false, s.sources),
		command.Define("lectionary.days", "Show the appointed readings of one lectionary between two dates. Give their passages to document.create for a sermon, or to plan.create as dated days.", false, s.days),
	)
}

func (s *service) sources(ctx context.Context, env *command.Env, _ struct{}) (Sources, error) {
	list := providers(ctx, env, s.r)
	out := Sources{On: len(list) > 0, Sources: []Source{}}
	for _, p := range list {
		raw, err := p.Call(ctx, env, sourcesCall{Type: "sources"})
		var reply struct {
			Sources []struct {
				ID   string `json:"id"`
				Name string `json:"name"`
			} `json:"sources"`
			Problem string `json:"problem"`
			Show    struct {
				Plans   bool `json:"plans"`
				Reader  bool `json:"reader"`
				Sermons bool `json:"sermons"`
			} `json:"show"`
		}
		if err == nil {
			err = json.Unmarshal(raw, &reply)
		}
		if err != nil {
			out.Problems = append(out.Problems, p.Name()+": "+err.Error())
			continue
		}
		out.Plans = out.Plans || reply.Show.Plans
		out.Reader = out.Reader || reply.Show.Reader
		out.Sermons = out.Sermons || reply.Show.Sermons
		if reply.Problem != "" {
			out.Problems = append(out.Problems, p.Name()+": "+reply.Problem)
		}
		for i, x := range reply.Sources {
			if i == maxSources {
				break
			}
			if x.ID != "" && x.Name != "" {
				out.Sources = append(out.Sources, Source{Key: p.ID() + ":" + x.ID, Name: clip(x.Name)})
			}
		}
	}
	return out, nil
}

func (s *service) days(ctx context.Context, env *command.Env, p DaysParams) (Days, error) {
	if p.From == "" {
		p.From = s.today()
	}
	if p.To == "" {
		p.To = p.From
	}
	var ends [2]time.Time
	for i, date := range []string{p.From, p.To} {
		t, err := time.Parse("2006-01-02", date)
		if err != nil || t.Year() < 1600 || t.Year() > 9000 {
			return Days{}, command.Errorf("bad_params", "%q is not a date; use YYYY-MM-DD", date)
		}
		ends[i] = t
	}
	if ends[1].Before(ends[0]) || ends[1].After(ends[0].AddDate(1, 0, 0)) {
		return Days{}, command.Errorf("bad_params", "ask for at most a year, from the first date to the last")
	}
	out := Days{Source: p.Source, Days: []Day{}}
	id, source, _ := strings.Cut(p.Source, ":")
	list := providers(ctx, env, s.r)
	i := slices.IndexFunc(list, func(x Provider) bool { return x.ID() == id })
	if i < 0 || source == "" {
		return Days{}, command.Errorf("not_found", "that lectionary's plugin is not installed or is turned off")
	}
	raw, err := list[i].Call(ctx, env, daysCall{Type: "days", Source: source, From: p.From, To: p.To})
	if err != nil {
		return Days{}, command.Errorf("failed", "%s: %v", list[i].Name(), err)
	}
	var reply struct {
		Days []struct {
			Date     string   `json:"date"`
			Name     string   `json:"name"`
			Readings []string `json:"readings"`
		} `json:"days"`
	}
	if err := json.Unmarshal(raw, &reply); err != nil {
		return Days{}, command.Errorf("failed", "%s sent readings OpenGlossa can't read", list[i].Name())
	}
	for _, d := range reply.Days {
		// Only dates asked for, with a name and something to read.
		if len(out.Days) == maxDays || d.Date < p.From || d.Date > p.To || d.Name == "" || len(d.Readings) == 0 {
			continue
		}
		day := Day{Date: d.Date, Name: clip(d.Name), Readings: []Reading{}}
		for k, text := range d.Readings {
			if k == maxPerDay {
				break
			}
			text = clip(text)
			day.Readings = append(day.Readings, Reading{Text: text, Passages: passages(text)})
		}
		out.Days = append(out.Days, day)
	}
	return out, nil
}

func clip(s string) string {
	s = strings.Join(strings.Fields(s), " ")
	if r := []rune(s); len(r) > maxText {
		return string(r[:maxText]) + "…"
	}
	return s
}

// passages reads the verses a reading names, such as "Psalm 80 or 80:1-7" or "Isaiah 1:1-9, 16-20". It
// takes the first choice and leaves out verses in brackets. A reading it cannot follow gives nothing,
// and is still shown as the lectionary words it. The core reads it (core/src/lectionary.rs).
func passages(text string) []core.RefResult {
	var ranges []verse.Range
	if err := corecmd.Pure("core.lectionary.passages", map[string]string{"text": text}, &ranges); err != nil {
		slog.Error("a reading could not be read", "error", err)
		return nil
	}
	var out []core.RefResult
	for _, r := range ranges {
		out = append(out, core.Ref(r))
	}
	return out
}
