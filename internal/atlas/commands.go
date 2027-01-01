package atlas

import (
	"context"
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Register adds the atlas commands; the data goes in dataDir/atlas.
func Register(r *command.Registry, dataDir string) {
	s := &Service{Dir: filepath.Join(dataDir, "atlas"), Base: source, Files: files, HTTP: &http.Client{Timeout: 5 * time.Minute}}
	s.Register(r)
}

func (s *Service) Register(r *command.Registry) {
	r.Add(
		command.Define("atlas.status", "Show whether the Bible's people, places and timeline data is installed, its size and its licence.", false,
			func(ctx context.Context, _ *command.Env, _ struct{}) (Status, error) { return s.status(ctx) }),
		command.Define("atlas.get", "Download and install the people, places and timeline data (Theographic Bible Metadata, about 3 MB, CC BY-SA 4.0) from GitHub. Nothing about you or your library is sent.", false,
			func(ctx context.Context, _ *command.Env, _ struct{}) (Status, error) {
				if err := s.install(ctx); err != nil {
					return Status{}, command.Errorf("download_failed", "%v", err)
				}
				return s.status(ctx)
			}),
		command.Define("atlas.remove", "Remove the people, places and timeline data.", false,
			func(ctx context.Context, _ *command.Env, _ struct{}) (Status, error) {
				s.mu.Lock()
				defer s.mu.Unlock()
				if err := os.Remove(s.path()); err != nil && !os.IsNotExist(err) {
					return Status{}, err
				}
				return s.status(ctx)
			}),
		command.Define("atlas.events", "List Bible events in time order with their dates: all of them, or those of a passage, of one person or place, or whose title has some words.", false, s.events),
		command.Define("atlas.find", "Find people and places of the Bible by name, or list those named in a passage.", false, s.find),
		command.Define("atlas.show", "Show one person or place: description, dates or coordinates, family, events and verses.", false, s.show),
	)
}

type Status struct {
	Installed   bool   `json:"installed"`
	People      int    `json:"people"`
	Places      int    `json:"places"`
	Events      int    `json:"events"`
	Bytes       int64  `json:"download_bytes"`
	Attribution string `json:"attribution"`
	Licence     string `json:"licence_url"`
}

func (s *Service) status(ctx context.Context) (Status, error) {
	out := Status{Attribution: Attribution, Licence: licenceURL}
	for _, f := range s.Files {
		out.Bytes += f.Size
	}
	var counts struct{ People, Places, Events int }
	err := s.query(ctx, "core.atlas.counts", struct{}{}, &counts)
	if errors.Is(err, errNotInstalled) {
		return out, nil
	}
	if err != nil {
		return out, err
	}
	out.Installed, out.People, out.Places, out.Events = true, counts.People, counts.Places, counts.Events
	return out, nil
}

// query asks the core for something from the data.
func (s *Service) query(ctx context.Context, id string, params, out any) error {
	db, err := s.open()
	if err != nil {
		return err
	}
	defer db.Close()
	c, err := db.Conn(ctx)
	if err != nil {
		return err
	}
	defer c.Close()
	return corecmd.On(c, id, params, out)
}

// read is query for a command, with a plain error when the data is not there.
func (s *Service) read(ctx context.Context, id string, params, out any) error {
	err := s.query(ctx, id, params, out)
	if errors.Is(err, errNotInstalled) {
		return command.Errorf("not_installed", "%v; atlas.get downloads it", err)
	}
	return err
}

// passage reads a reference into the first and last verse it covers.
func passage(ref string) (verse.Range, error) {
	r, err := verse.Parse(ref)
	if err != nil {
		return r, command.Errorf("bad_params", "%v", err)
	}
	return r, nil
}

type EventsParams struct {
	Ref    string `json:"ref,omitempty" desc:"Only events told in this passage, e.g. \"Exod 14\""`
	Of     string `json:"of,omitempty" desc:"Only events of this person or place: an id from atlas.find"`
	Q      string `json:"q,omitempty" desc:"Only events whose title has these words"`
	Limit  int    `json:"limit,omitempty" desc:"Most events (default 100)"`
	Offset int    `json:"offset,omitempty" desc:"How many events to skip"`
}

type Thing struct {
	ID     string `json:"id"`
	Kind   string `json:"kind" desc:"person or place"`
	Name   string `json:"name"`
	About  string `json:"about,omitempty" desc:"The start of its description"`
	Verses int    `json:"verses" desc:"How many verses name it"`
}

type Event struct {
	ID       int     `json:"id"`
	Title    string  `json:"title"`
	Year     int     `json:"year" desc:"Astronomical year: 0 is 1 BC"`
	Date     string  `json:"date" desc:"The year as read, such as 1491 BC"`
	Duration string  `json:"duration,omitempty"`
	PartOf   string  `json:"part_of,omitempty"`
	Ref      string  `json:"ref,omitempty" desc:"The first verse that tells it"`
	People   []Thing `json:"people"`
	Places   []Thing `json:"places"`
}

type Events struct {
	Events      []Event `json:"events"`
	Total       int     `json:"total"`
	Attribution string  `json:"attribution"`
}

func (s *Service) events(ctx context.Context, _ *command.Env, p EventsParams) (Events, error) {
	out := Events{Events: []Event{}, Attribution: Attribution}
	q := map[string]any{"of": p.Of, "q": p.Q, "limit": p.Limit, "offset": p.Offset}
	if strings.TrimSpace(p.Ref) != "" {
		r, err := passage(p.Ref)
		if err != nil {
			return out, err
		}
		q["start"], q["end"] = r.Start, r.End
	}
	err := s.read(ctx, "core.atlas.events", q, &out)
	return out, err
}

type FindParams struct {
	Q     string `json:"q,omitempty" desc:"A name or part of one"`
	Ref   string `json:"ref,omitempty" desc:"Only those named in this passage"`
	Kind  string `json:"kind,omitempty" enum:"person,place" desc:"Only people or only places"`
	Limit int    `json:"limit,omitempty" desc:"Most results (default 50)"`
}

type Found struct {
	Things      []Thing `json:"things"`
	Attribution string  `json:"attribution"`
}

func (s *Service) find(ctx context.Context, _ *command.Env, p FindParams) (Found, error) {
	out := Found{Things: []Thing{}, Attribution: Attribution}
	if strings.TrimSpace(p.Q) == "" && strings.TrimSpace(p.Ref) == "" {
		return out, command.Errorf("bad_params", "give a name (q) or a passage (ref)")
	}
	q := map[string]any{"q": p.Q, "kind": p.Kind, "limit": p.Limit}
	if strings.TrimSpace(p.Ref) != "" {
		r, err := passage(p.Ref)
		if err != nil {
			return out, err
		}
		q["start"], q["end"] = r.Start, r.End
	}
	err := s.read(ctx, "core.atlas.find", q, &out.Things)
	return out, err
}

type ShowParams struct {
	ID string `json:"id" required:"true" desc:"A person's or place's id, from atlas.find or atlas.events"`
}

type Relative struct {
	Relation string `json:"relation" desc:"father, mother, partners, children or siblings"`
	ID       string `json:"id"`
	Name     string `json:"name"`
}

type Detail struct {
	Thing
	Description string     `json:"description,omitempty"`
	Also        string     `json:"also_called,omitempty"`
	Type        string     `json:"type,omitempty" desc:"A person's gender, or the kind of place"`
	Born        string     `json:"born,omitempty"`
	Died        string     `json:"died,omitempty"`
	Latitude    *float64   `json:"latitude,omitempty"`
	Longitude   *float64   `json:"longitude,omitempty"`
	Precision   string     `json:"precision,omitempty" desc:"How sure the coordinates are"`
	Family      []Relative `json:"family"`
	Refs        []string   `json:"refs" desc:"Verses that name it, as OSIS references"`
	Events      []Event    `json:"events"`
	Attribution string     `json:"attribution"`
}

func (s *Service) show(ctx context.Context, _ *command.Env, p ShowParams) (Detail, error) {
	out := Detail{Family: []Relative{}, Refs: []string{}, Events: []Event{}, Attribution: Attribution}
	err := s.read(ctx, "core.atlas.show", p, &out)
	var failed *command.Error
	if errors.As(err, &failed) && failed.Code == "not_found" {
		return out, command.Errorf("not_found", "no person or place %q", p.ID)
	}
	return out, err
}
