package cite

import (
	"context"
	"encoding/json"
	"errors"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/appdir"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/coretask"
	"github.com/Perlsowisdom/glossa/internal/csl"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Downloading more citation styles is a network feature, so it is off until the person turns it on
// (ADR 0014, docs/privacy.md). It reads two public places in the CSL project's repository,
// github.com/citation-style-language/styles: the list of style names (through GitHub's tree API)
// and one raw style file. Nothing about the person, their documents or what they search for is
// sent: the words are matched on this computer against the list.
//
// Searching and downloading are tasks of the Rust core (core/src/commands/cite/styles.rs). Go starts
// them only when the switch is on.
const (
	ListURLEnv = "GLOSSA_CSL_LIST_URL"
	RawURLEnv  = "GLOSSA_CSL_RAW_URL"

	defaultListURL = "https://api.github.com/repos/citation-style-language/styles/git/trees/"
	defaultRawURL  = "https://raw.githubusercontent.com/citation-style-language/styles/master/"

	// SendsWords is said beside the switch and in docs/privacy.md.
	SendsWords = "Asks GitHub (github.com/citation-style-language/styles) for the list of style names, and for a style's file when you download it. " +
		"It sends nothing about you, your documents or what you search for: the words are matched on this computer."
)

// Downloader searches and downloads styles.
type Downloader struct {
	userStyles      string
	listURL, rawURL string
}

// NewDownloader makes the downloader. The addresses come from GLOSSA_CSL_LIST_URL and
// GLOSSA_CSL_RAW_URL when set (for tests), else the CSL project's repository.
func NewDownloader(userStyles string) *Downloader {
	d := &Downloader{userStyles: userStyles, listURL: defaultListURL, rawURL: defaultRawURL}
	if u := appdir.Getenv(ListURLEnv); u != "" {
		d.listURL = strings.TrimRight(u, "/") + "/"
	}
	if u := appdir.Getenv(RawURLEnv); u != "" {
		d.rawURL = strings.TrimRight(u, "/") + "/"
	}
	return d
}

// Online is the state of the switch.
type Online struct {
	Enabled bool   `json:"enabled"`
	Sends   string `json:"sends" desc:"Exactly what is sent and where"`
}

func (d *Downloader) enabled(ctx context.Context, env *command.Env) (bool, error) {
	if !hasLibrary(env) {
		return false, nil
	}
	return store.Read[bool](ctx, env.Store, "cite.styles.online", struct{}{})
}

func (d *Downloader) require(ctx context.Context, env *command.Env) error {
	on, err := d.enabled(ctx, env)
	if err != nil {
		return err
	}
	if !on {
		return command.Errorf("off", "Downloading styles is turned off. Turn it on in Settings → Books and Bibles first.")
	}
	return nil
}

func (d *Downloader) online(ctx context.Context, env *command.Env, _ struct{}) (Online, error) {
	on, err := d.enabled(ctx, env)
	return Online{Enabled: on, Sends: SendsWords}, err
}

func (d *Downloader) setOnline(on bool) func(context.Context, *command.Env, struct{}) (Online, error) {
	return func(ctx context.Context, env *command.Env, _ struct{}) (Online, error) {
		if !hasLibrary(env) {
			return Online{}, command.Errorf("unavailable", "this needs an open library")
		}
		name := "cite.styles.disable"
		if on {
			name = "cite.styles.enable"
		}
		_, err := store.Write[any](ctx, env.Store, name, struct{}{})
		return Online{Enabled: on, Sends: SendsWords}, err
	}
}

// Searching -------------------------------------------------------------------------------------

// taskTime is how long a search or a download may take, its requests together.
const taskTime = 90 * time.Second

// run does one of the core's style tasks and reads its answer into out.
func (d *Downloader) run(ctx context.Context, work string, params map[string]any, out any) error {
	params["list_url"] = d.listURL
	limited, cancel := context.WithTimeout(ctx, taskTime)
	defer cancel()
	got, err := coretask.Run(limited, map[string]any{"work": work, "params": d.here(params)}, nil, nil, nil)
	var fault *coretask.Fault
	switch {
	case err == nil:
		return json.Unmarshal(got, out)
	case ctx.Err() != nil:
		return ctx.Err()
	case limited.Err() != nil, errors.As(err, &fault) && fault.Code == "net":
		return command.Errorf("unavailable", "Could not reach the styles site. Check the internet connection and try again.")
	case fault != nil:
		return command.Errorf(fault.Code, "%s", fault.Detail)
	}
	return err
}

// Found is a style that can be downloaded.
type Found struct {
	ID        string `json:"id"`
	Name      string `json:"name" desc:"The style's name as written in the repository"`
	Dependent bool   `json:"dependent" desc:"A journal's style that follows another (its parent is fetched with it)"`
	Have      bool   `json:"have" desc:"Already here: bundled or downloaded"`
}

// SearchParams is a search for styles to download.
type SearchParams struct {
	Query string `json:"query" required:"true" desc:"Words in the style's name, e.g. chicago author or nature"`
	Limit int    `json:"limit,omitempty" desc:"Most to return (default 40)"`
}

// SearchResult lists styles found.
type SearchStylesResult struct {
	Styles []Found `json:"styles"`
	Total  int     `json:"total"`
}

// here is params with where the styles already here are: the bundled ones and the downloaded ones' folder.
func (d *Downloader) here(params map[string]any) map[string]any {
	params["dir"], params["bundled"] = d.userStyles, csl.BundledIDs()
	return params
}

func (d *Downloader) search(ctx context.Context, env *command.Env, p SearchParams) (SearchStylesResult, error) {
	var out SearchStylesResult
	if err := d.require(ctx, env); err != nil {
		return out, err
	}
	err := d.run(ctx, "cite_styles_search", map[string]any{"query": p.Query, "limit": p.Limit}, &out)
	return out, err
}

// Downloading -----------------------------------------------------------------------------------

// DownloadParams names a style to download.
type DownloadParams struct {
	ID string `json:"id" required:"true" desc:"The style's id from the search, e.g. chicago-author-date"`
}

// Downloaded says what was saved.
type Downloaded struct {
	Style   csl.StyleEntry `json:"style"`
	Parent  string         `json:"parent,omitempty" desc:"The style it follows, downloaded with it"`
	Licence string         `json:"licence" desc:"The style's licence, kept beside it"`
}

func (d *Downloader) download(ctx context.Context, env *command.Env, p DownloadParams) (Downloaded, error) {
	if err := d.require(ctx, env); err != nil {
		return Downloaded{}, err
	}
	var got struct{ Title, Class, Parent, Licence string }
	params := map[string]any{"id": p.ID, "raw_url": d.rawURL, "today": time.Now().Format("2006-01-02")}
	if err := d.run(ctx, "cite_styles_download", params, &got); err != nil {
		return Downloaded{}, err
	}
	return Downloaded{Style: csl.StyleEntry{ID: p.ID, Title: got.Title, Class: got.Class, Source: "added"}, Parent: got.Parent, Licence: got.Licence}, nil
}

// RemoveParams names a downloaded style to remove.
type RemoveParams struct {
	ID string `json:"id" required:"true" desc:"The style's id"`
}

func (d *Downloader) remove(_ context.Context, _ *command.Env, p RemoveParams) (struct{}, error) {
	return store.Pure[struct{}]("cite.styles.remove", d.here(map[string]any{"id": p.ID}))
}
