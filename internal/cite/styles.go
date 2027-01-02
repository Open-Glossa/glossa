package cite

import (
	"context"
	"io"
	"net/http"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/Perlsowisdom/glossa/internal/appdir"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/csl"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Downloading more citation styles is a network feature, so it is off until the person turns it on
// (ADR 0014, docs/privacy.md). It reads two public places in the CSL project's repository,
// github.com/citation-style-language/styles: the list of style names (through GitHub's tree API)
// and one raw style file. Nothing about the person, their documents or what they search for is
// sent: the words are matched on this computer against the list.
//
// What is done with the answers (reading the list, matching, checking a style, saving it with its
// licence note) is the Rust core's (core/src/commands/cite/styles.rs). Go only fetches, because the
// web version's core has no network of its own.
const (
	ListURLEnv = "GLOSSA_CSL_LIST_URL"
	RawURLEnv  = "GLOSSA_CSL_RAW_URL"

	defaultListURL = "https://api.github.com/repos/citation-style-language/styles/git/trees/"
	defaultRawURL  = "https://raw.githubusercontent.com/citation-style-language/styles/master/"

	// SendsWords is said beside the switch and in docs/privacy.md.
	SendsWords = "Asks GitHub (github.com/citation-style-language/styles) for the list of style names, and for a style's file when you download it. " +
		"It sends nothing about you, your documents or what you search for: the words are matched on this computer."

	switchKey   = "connect.csl-styles" // under connect. so the switch stays on this device (store/remote.go)
	maxStyle    = 2 << 20
	listMaxAge  = time.Hour
	listMaxSize = 8 << 20
)

// Downloader searches and downloads styles.
type Downloader struct {
	userStyles      string
	listURL, rawURL string
	http            *http.Client
	mu              sync.Mutex
	index           []styleName
	indexAt         time.Time
	now             func() time.Time
}

type styleName struct {
	ID        string `json:"id"`
	Dependent bool   `json:"dependent"`
}

// NewDownloader makes the downloader. The addresses come from GLOSSA_CSL_LIST_URL and
// GLOSSA_CSL_RAW_URL when set (for tests), else the CSL project's repository.
func NewDownloader(userStyles string) *Downloader {
	d := &Downloader{userStyles: userStyles, listURL: defaultListURL, rawURL: defaultRawURL, now: time.Now,
		http: &http.Client{Timeout: 30 * time.Second, Transport: &http.Transport{MaxIdleConnsPerHost: 2, IdleConnTimeout: 30 * time.Second, Proxy: http.ProxyFromEnvironment}}}
	if u := appdir.Getenv(ListURLEnv); u != "" {
		d.listURL = strings.TrimRight(u, "/") + "/"
	}
	if u := appdir.Getenv(RawURLEnv); u != "" {
		d.rawURL = strings.TrimRight(u, "/") + "/"
	}
	return d
}

// Close drops idle connections.
func (d *Downloader) Close() { d.http.CloseIdleConnections() }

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

func (d *Downloader) get(ctx context.Context, u string, limit int64) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "Glossa")
	req.Header.Set("Accept", "application/vnd.github+json, text/plain, */*")
	res, err := d.http.Do(req)
	if err != nil {
		if ctx.Err() != nil {
			return nil, ctx.Err()
		}
		return nil, command.Errorf("unavailable", "Could not reach the styles site. Check the internet connection and try again.")
	}
	defer res.Body.Close()
	if res.StatusCode == http.StatusNotFound {
		return nil, command.Errorf("not_found", "That style is not in the styles repository.")
	}
	if res.StatusCode == http.StatusForbidden || res.StatusCode == http.StatusTooManyRequests {
		return nil, command.Errorf("unavailable", "The styles site is asking for a pause (too many requests). Try again in a while.")
	}
	if res.StatusCode != http.StatusOK {
		return nil, command.Errorf("unavailable", "The styles site answered with an error (%d). Try again later.", res.StatusCode)
	}
	b, err := io.ReadAll(io.LimitReader(res.Body, limit+1))
	if err != nil {
		return nil, command.Errorf("unavailable", "The download was interrupted. Try again.")
	}
	if int64(len(b)) > limit {
		return nil, command.Errorf("failed", "The answer was larger than expected, so it was not used.")
	}
	return b, nil
}

// listing is what the core reads out of one folder's list.
type listing struct {
	Names        []styleName `json:"names"`
	DependentSHA string      `json:"dependent_sha"`
}

func (d *Downloader) list(ctx context.Context, ref string, dependent bool) (listing, error) {
	b, err := d.get(ctx, d.listURL+ref, listMaxSize)
	if err != nil {
		return listing{}, err
	}
	return store.Pure[listing]("cite.styles.parse_list", map[string]any{"body": string(b), "dependent": dependent})
}

func (d *Downloader) names(ctx context.Context) ([]styleName, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.index != nil && d.now().Sub(d.indexAt) < listMaxAge {
		return d.index, nil
	}
	root, err := d.list(ctx, "master", false)
	if err != nil {
		return nil, err
	}
	out := root.Names
	if root.DependentSHA != "" {
		dep, err := d.list(ctx, root.DependentSHA, true)
		if err != nil {
			return nil, err
		}
		out = append(out, dep.Names...)
	}
	d.index, d.indexAt = out, d.now()
	return out, nil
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
	if err := d.require(ctx, env); err != nil {
		return SearchStylesResult{}, err
	}
	names, err := d.names(ctx)
	if err != nil {
		return SearchStylesResult{}, err
	}
	return store.Pure[SearchStylesResult]("cite.styles.find", d.here(map[string]any{"names": names, "query": p.Query, "limit": p.Limit}))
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
	names, err := d.names(ctx)
	if err != nil {
		return Downloaded{}, err
	}
	path, err := store.Pure[string]("cite.styles.locate", map[string]any{"names": names, "id": p.ID})
	if err != nil {
		return Downloaded{}, err
	}
	return d.fetch(ctx, p.ID, path, 0)
}

// fetch downloads one style file and has the core check and save it, fetching first the style it follows when
// that one is not here.
func (d *Downloader) fetch(ctx context.Context, id, path string, depth int) (Downloaded, error) {
	if depth > 2 {
		return Downloaded{}, command.Errorf("failed", "The style %q follows too many other styles.", id)
	}
	b, err := d.get(ctx, d.rawURL+path, maxStyle)
	if err != nil {
		return Downloaded{}, err
	}
	if !utf8.Valid(b) {
		return Downloaded{}, command.Errorf("failed", "That file is not a usable style (it is not UTF-8 text), so it was not saved.")
	}
	params := d.here(map[string]any{"id": id, "body": string(b), "from": d.rawURL + path, "today": d.now().Format("2006-01-02")})
	type saved struct {
		NeedParent                    string `json:"need_parent"`
		Title, Class, Parent, Licence string
	}
	got, err := store.Pure[saved]("cite.styles.save", params)
	if err == nil && got.NeedParent != "" {
		if _, err := d.fetch(ctx, got.NeedParent, got.NeedParent+".csl", depth+1); err != nil {
			return Downloaded{}, err
		}
		got, err = store.Pure[saved]("cite.styles.save", params)
	}
	if err != nil {
		return Downloaded{}, err
	}
	return Downloaded{Style: csl.StyleEntry{ID: id, Title: got.Title, Class: got.Class, Source: "added"}, Parent: got.Parent, Licence: got.Licence}, nil
}

// RemoveParams names a downloaded style to remove.
type RemoveParams struct {
	ID string `json:"id" required:"true" desc:"The style's id"`
}

func (d *Downloader) remove(_ context.Context, _ *command.Env, p RemoveParams) (struct{}, error) {
	return store.Pure[struct{}]("cite.styles.remove", d.here(map[string]any{"id": p.ID}))
}
