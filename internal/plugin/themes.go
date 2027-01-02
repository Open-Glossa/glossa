package plugin

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"path"
	"regexp"
	"slices"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// A theme is a plugin of kind "theme": a stylesheet that may set only Glossa's design tokens (the custom
// properties at the top of frontend/src/style.css, listed in docs/themes.md), inside :root, the light and dark
// selectors and a high-contrast selector, plus @font-face for fonts bundled in the theme. Everything else is
// dropped when the theme is checked, and the install screen says what was dropped. There is no CSS parser
// library: the grammar accepted here is small, and it fails closed.

// ThemeTokens are the design tokens a theme may set. A test checks that this list, frontend/src/style.css and
// docs/themes.md agree.
var ThemeTokens = []string{
	"--bg", "--panel", "--fg", "--muted", "--line", "--accent", "--accent-fg", "--focus",
	"--ok", "--ok-bg", "--warn", "--warn-bg", "--bad", "--bad-bg", "--mark", "--reading",
	"--rail-bg", "--rail-hover", "--rail-on", "--tip-bg", "--tip-fg",
	"--fill", "--fill-fg", "--fill-soft", "--fill-soft-fg", "--track", "--knob", "--well", "--well-on", "--hover", "--shadow-sm",
	"--chip-bg", "--chip-line", "--chip-line-hover", "--ghost-hover",
	"--verse", "--faint", "--saved", "--quote-bg", "--text",
	"--pop-bg", "--pop-line", "--pop-shadow", "--bar-bg", "--bar-line",
	"--hl-yellow", "--hl-green", "--hl-blue", "--hl-pink", "--hl-purple", "--hl-orange",
	"--hl-yellow-bg", "--hl-green-bg", "--hl-blue-bg", "--hl-pink-bg", "--hl-purple-bg", "--hl-orange-bg",
}

func isToken(name string) bool { return slices.Contains(ThemeTokens, name) }

// Fonts bundled in a theme.
const (
	MaxFontBytes = 2 << 20
	MaxFonts     = 6
)

var fontExt = map[string]string{".woff2": "font/woff2", ".woff": "font/woff", ".ttf": "font/ttf", ".otf": "font/otf"}

// FilterTheme keeps only what a theme may do. fontOK says whether a relative path is a font file bundled in
// the theme (nil: none are). It returns the cleaned CSS and what was dropped, in plain words. The check is in
// the Rust core (core/src/theme.rs), which says what font files it wants to know about.
func FilterTheme(css string, fontOK func(string) bool) (string, []string) {
	request := struct {
		CSS    string   `json:"css"`
		Tokens []string `json:"tokens"`
		Fonts  []string `json:"fonts"`
	}{CSS: css, Tokens: ThemeTokens, Fonts: []string{}}
	var out struct {
		CSS     string   `json:"css"`
		Dropped []string `json:"dropped"`
		Asked   []string `json:"asked"`
	}
	ask := func() bool {
		raw, err := json.Marshal(request)
		return err == nil && json.Unmarshal([]byte(coreThemeFilter(raw)), &out) == nil
	}
	ok := ask()
	// A font the theme brings changes what is kept, so the check is made again knowing which those are. One
	// font face can hide the next file a source list names, so this goes on until nothing new is asked for.
	seen := map[string]bool{}
	for more := ok; more; {
		more = false
		for _, rel := range out.Asked {
			if !seen[rel] {
				seen[rel] = true
				if fontFile(rel, fontOK) {
					request.Fonts, more = append(request.Fonts, rel), true
				}
			}
		}
		if more {
			ok = ask()
			more = ok
		}
	}
	if !ok { // fails closed
		return "", []string{"The stylesheet could not be checked"}
	}
	return out.CSS, out.Dropped
}

func fontFile(rel string, fontOK func(string) bool) bool {
	if fontOK == nil || !safeFileName(rel) {
		return false
	}
	if _, ok := fontExt[strings.ToLower(path.Ext(rel))]; !ok {
		return false
	}
	return fontOK(rel)
}

// checkTheme runs a theme's stylesheet through the filter and records what was dropped.
func checkTheme(dir string, m Manifest, r Report) Report {
	if m.Theme == "" || !safeFileName(m.Theme) {
		return r
	}
	raw, err := readPluginFile(dir, m.Theme, MaxThemeBytes)
	if err != nil {
		r.Problems = append(r.Problems, fmt.Sprintf("The stylesheet %s %s.", m.Theme, err))
		return r
	}
	css, dropped := FilterTheme(string(raw), func(rel string) bool {
		b, err := readPluginFile(dir, rel, MaxFontBytes)
		return err == nil && len(b) > 0
	})
	r.Theme, r.Dropped = css, dropped
	if !strings.Contains(css, "--") {
		r.Problems = append(r.Problems, "The stylesheet sets none of OpenGlossa's design tokens, so the theme would change nothing.")
	}
	return r
}

// ThemeInfo is an installed theme.
type ThemeInfo struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	CSS  string `json:"css" desc:"The cleaned stylesheet, with its fonts inlined"`
}

// ThemesOut is plugin.themes' result.
type ThemesOut struct {
	Themes []ThemeInfo `json:"themes"`
}

func (m *Manager) themes(ctx context.Context, env *command.Env, _ struct{}) (ThemesOut, error) {
	out := ThemesOut{Themes: []ThemeInfo{}}
	if m.AllOff() {
		return out, nil
	}
	for _, e := range m.installed() {
		if e.Manifest.Kind != KindTheme || !e.State.Enabled {
			continue
		}
		rep := checkTheme(e.Dir, e.Manifest, Report{Manifest: e.Manifest})
		if !rep.OK() {
			continue
		}
		out.Themes = append(out.Themes, ThemeInfo{ID: e.Manifest.ID, Name: e.Manifest.Name, CSS: inlineFonts(e.Dir, rep.Theme)})
	}
	return out, nil
}

var fontURL = regexp.MustCompile(`url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)`)

// inlineFonts replaces each bundled font file's path with the file's own bytes, so the page needs no
// address for it.
func inlineFonts(dir, css string) string {
	return fontURL.ReplaceAllStringFunc(css, func(u string) string {
		m := fontURL.FindStringSubmatch(u)
		rel := firstNonEmpty(m[1], firstNonEmpty(m[2], m[3]))
		b, err := readPluginFile(dir, rel, MaxFontBytes)
		if err != nil {
			return `local("")`
		}
		mime := fontExt[strings.ToLower(path.Ext(rel))]
		return fmt.Sprintf(`url("data:%s;base64,%s")`, mime, base64.StdEncoding.EncodeToString(b))
	})
}
