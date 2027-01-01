// Package plugin is the plugin host (ADR 0017): it reads a plugin's plugin.json, checks a plugin folder,
// runs a plugin's JavaScript in a runtime that sees only a frozen glossa object, and holds the installed
// plugins and themes. Nothing in a plugin's runtime reaches files, the network, processes or the window
// except through a permission the plugin declared and the person approved.
package plugin

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/cite"
	"github.com/Perlsowisdom/glossa/internal/command/core"
)

// APIVersion is the version of the glossa object that plugins are written against.
const APIVersion = 1

// Kind is what a plugin is.
type Kind string

const (
	KindConnection Kind = "connection"
	KindTool       Kind = "tool"
	KindTheme      Kind = "theme"
	// KindSync is a transport for device sync (ADR 0017): it keeps the encrypted sync files somewhere, and sees nothing else.
	KindSync Kind = "sync"
)

// BuiltInIDs are the ids of the plugins that ship with Glossa (ADR 0017). Only those plugins may use them.
var BuiltInIDs = []string{"any", "readwise", "obsidian", "zotero", "calibre", "bookfusion", "sync", "foldersync", "googledrive", "audio", "lectionaries"}

// Menu is one entry a plugin adds to Glossa's menus.
type Menu struct {
	ID    string   `json:"id"`
	Label string   `json:"label"`
	Where []string `json:"where"`
	When  string   `json:"when,omitempty"` // "" (always) or "ready" (shown only when the plugin's ready() says yes)
	// LinkedLabel, when set, is the label for an item the plugin already has a link to (for example "Update in
	// Any" where Label is "Send to Any"). Glossa asks which label applies when a note's or sermon's menu opens.
	LinkedLabel string `json:"linkedLabel,omitempty"`
	// Action "sync" makes the entry run the plugin's sync (the same as Sync now) instead of its menu(), and show
	// the summary. Only for Documents, and only for a plugin that can sync.
	Action string `json:"action,omitempty"`
}

// MenuPlaces are the places a menu entry can go.
var MenuPlaces = []string{"note", "sermon", "highlight", "book", "work", "library"}

// Option is one choice of a select field.
type Option struct {
	Value string `json:"value"`
	Label string `json:"label"`
}

// Field is one line of a plugin's settings card.
type Field struct {
	ID      string   `json:"id"`
	Type    string   `json:"type"` // text, secret, select, checkbox, folder, loopback
	Label   string   `json:"label"`
	Help    string   `json:"help,omitempty"`
	Scope   string   `json:"scope,omitempty"` // device (the default) or library
	Options []Option `json:"options,omitempty"`
	Default string   `json:"default,omitempty"` // select: the option in force until the person chooses; checkbox: "true" when it starts on
	Hidden  bool     `json:"hidden,omitempty"`  // kept for the plugin, not drawn
}

// Button is a button on a plugin's settings card.
type Button struct {
	ID    string `json:"id"`
	Label string `json:"label"`
	// When is "" (always), "ready" (only while the plugin's ready() says yes) or "notReady" (only while it says no).
	When string `json:"when,omitempty"`
	// Action "syncAll" makes the button run the plugin's sync and ask it to look at everything again, not only what
	// changed (the sync's reason is "all"), and show the same summary as Sync now. Needs the sync permission.
	Action string `json:"action,omitempty"`
}

// CommandArg is one argument of a command a plugin adds.
type CommandArg struct {
	Type        string   `json:"type"` // string, number, integer or boolean
	Description string   `json:"description"`
	Required    bool     `json:"required,omitempty"`
	Enum        []string `json:"enum,omitempty"` // for a string: the values allowed
}

// Command is a command a plugin adds for other apps and AI tools to run. Glossa lists it as plugin.<pluginId>.<id>
// while the plugin is installed and on.
type Command struct {
	ID          string `json:"id"`
	Description string `json:"description"`
	// Writes says the command changes the library, settings or files. A plugin with a permission that can change the library
	// is treated as writing whatever it says, because Glossa cannot see what its code does.
	Writes bool                  `json:"writes,omitempty"`
	Args   map[string]CommandArg `json:"args,omitempty"`
}

// Limits on the commands a plugin adds.
const (
	MaxCommands       = 20
	MaxCommandArgs    = 12
	MaxCommandDescLen = 300
)

// CommandWrites are the permissions that can change the library.
var CommandWrites = []string{PermItemsWrite, PermBooksAdd, PermLinks, PermReading, PermHighlightsEdit}

// SyncWords are the words and the default of a plugin that joins Sync now and the sync when Glossa opens, for one
// that does not "sync" in both directions (a plugin that only brings things in says "Import from X now").
type SyncWords struct {
	// Button is the card's button, such as "Import from Readwise now". The default is "Sync with <name> now".
	Button string `json:"button,omitempty"`
	// OpenLabel is the switch for the sync when Glossa opens. The default is "Sync with <name> when Glossa opens".
	OpenLabel string `json:"openLabel,omitempty"`
	// OnOpen says whether that switch starts on (the default) or off. The person can always change it.
	OnOpen *bool `json:"onOpen,omitempty"`
}

// Card is a plugin's settings card.
type Card struct {
	Fields  []Field  `json:"fields,omitempty"`
	Buttons []Button `json:"buttons,omitempty"`
}

// Manifest is plugin.json.
type Manifest struct {
	ID          string   `json:"id"`
	Name        string   `json:"name"`
	Version     string   `json:"version"`
	Author      string   `json:"author"`
	Licence     string   `json:"licence"`
	MinGlossa   string   `json:"minGlossa"`
	APIVersion  int      `json:"apiVersion"`
	Kind        Kind     `json:"kind"`
	Permissions []string `json:"permissions"`
	Main        string   `json:"main,omitempty"`
	Theme       string   `json:"theme,omitempty"`
	Icon        string   `json:"icon,omitempty"`
	Description string   `json:"description,omitempty"`
	// Sends is one plain sentence saying exactly what the plugin sends and where. Settings → Privacy shows it.
	Sends    string     `json:"sends,omitempty"`
	Links    string     `json:"links,omitempty"` // "device" or "library", with the links permission
	Menus    []Menu     `json:"menus,omitempty"`
	Commands []Command  `json:"commands,omitempty"`
	Settings *Card      `json:"settings,omitempty"`
	Sync     *SyncWords `json:"sync,omitempty"`
	// OAuth declares the provider a plugin with the auth:oauth permission signs in to (ADR 0024).
	OAuth *OAuthDecl `json:"oauth,omitempty"`
}

var (
	idRe      = regexp.MustCompile(`^[a-z0-9]+(-[a-z0-9]+)*$`)
	semverRe  = regexp.MustCompile(`^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$`)
	spdxRe    = regexp.MustCompile(`^[A-Za-z0-9.+-]+( (AND|OR|WITH) [A-Za-z0-9.+-]+)*$`)
	hostRe    = regexp.MustCompile(`^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}$`)
	fieldIDRe = regexp.MustCompile(`^[a-z][a-zA-Z0-9]*$`)
	// commandIDRe is a command's id and an argument's name: lowercase words and underscores.
	commandIDRe = regexp.MustCompile(`^[a-z][a-z0-9]*(_[a-z0-9]+)*$`)
)

// Limits on a plugin folder's files, in bytes.
const (
	MaxCodeBytes  = 1 << 20   // the main file
	MaxThemeBytes = 512 << 10 // a stylesheet
)

// Permission kinds, in the form plugin.json declares them.
const (
	PermItemsRead  = "items.read"
	PermItemsWrite = "items.write"
	PermLinks      = "links"
	PermFolder     = "folder"
	// PermFolderRead lets a plugin list and read files in one folder the person chose, and nothing more: it cannot write there.
	PermFolderRead = "folder:read"
	// PermBooksAdd lets a plugin hand Glossa a book file to add to the library, as if the person had added it. It cannot change or remove a book.
	PermBooksAdd = "books.add"
	// PermBooksFile lets a plugin get a handle to the original file of a library book, to send it somewhere (net.fetch bodyBytes or multipart).
	// It passes the whole-file licence check first: a personal copy, or a book whose licence does not allow a copy to leave the computer, is refused (ADR 0025).
	PermBooksFile = "books.file"
	// PermTextRead lets a plugin read Bible and book text in the person's library. What it gets passes through the same licence
	// gate as the text MCP and the local API give other programs: a book whose licence refuses text gives an error, never the text.
	PermTextRead = "text.read"
	// PermFolderSync lets a sync plugin make, replace and delete the encrypted sync files in one folder the person chose,
	// and nothing else. Only the sync kind may ask for it, and the sync kind may not ask for PermFolder.
	PermFolderSync = "folder:sync"
	PermSecret     = "secret"
	PermSettings   = "settings"
	PermSync       = "sync"
	PermCite       = "cite"
	// PermReading lets a plugin see where the person is in their books and how long they read, and move the place in a book
	// the way turning to it would. Reading time is kept on this device and leaves it only through a plugin that has this permission.
	PermReading = "reading"
	// PermHighlightsEdit lets a plugin change the colour and the note of the highlights in the person's books, and move one to the bin (where it
	// can be brought back from the highlight's history). It cannot make, move or erase one for good: new highlights go through items.placeAnnotations.
	PermHighlightsEdit = "highlights.edit"
	// PermLectionary lets a plugin give the appointed readings shown in reading plans, the Bible and sermons (ADR 0039). It hands over references only.
	PermLectionary = "lectionary"
	// PermLoopbackAsk lets the person type the address of a program on this computer in the plugin's card
	// (a "loopback" field). After that, and only for that one port, the plugin may talk to it.
	PermLoopbackAsk = "net:loopback:ask"
	// PermAuthOAuth lets a plugin sign the person in to the one provider its plugin.json declares ("oauth"), with the scopes it declares,
	// and use the sign-in with net.fetch (auth: true). Glossa keeps the tokens; the plugin never sees them (ADR 0024).
	PermAuthOAuth = "auth:oauth"
)

// Perm is a parsed permission.
type Perm struct {
	Kind string // one of the Perm constants, "net", "net:loopback" or "audio"
	Host string // for net and audio
	Port int    // for net:loopback
}

// ParsePerm reads one permission string. It does not say whether the permission is available yet.
func ParsePerm(s string) (Perm, error) {
	r := coreCheck(coreRequest{Op: "perm", Perm: s})
	if r.Kind == "" {
		return Perm{}, errors.New(r.problem())
	}
	return Perm{Kind: r.Kind, Host: r.Host, Port: r.Number}, nil
}

// Perms is what a plugin was granted, ready to ask.
type Perms struct {
	kinds map[string]bool
	Hosts map[string]bool
	Ports map[int]bool
}

// NewPerms parses the permission strings. Unknown ones are an error.
func NewPerms(list []string) (Perms, error) {
	p := Perms{kinds: map[string]bool{}, Hosts: map[string]bool{}, Ports: map[int]bool{}}
	for _, s := range list {
		q, err := ParsePerm(s)
		if err != nil {
			return p, err
		}
		switch q.Kind {
		case "net":
			p.Hosts[q.Host] = true
		case "net:loopback":
			p.Ports[q.Port] = true
		default:
			p.kinds[q.Kind] = true
		}
	}
	return p, nil
}

// Has tells whether a permission of that kind (items.read, links, ...) was declared.
func (p Perms) Has(kind string) bool { return p.kinds[kind] }

// ParseManifest reads plugin.json. It only decodes: Validate says what is wrong with it.
func ParseManifest(data []byte) (Manifest, error) {
	var m Manifest
	if err := json.Unmarshal(data, &m); err != nil {
		return m, fmt.Errorf("plugin.json is not valid: %v", err)
	}
	return m, nil
}

// CompareVersion compares two versions by their numbers (a pre-release is ignored). It returns -1, 0 or 1.
func CompareVersion(a, b string) int {
	pa, pb := versionNumbers(a), versionNumbers(b)
	for i := range pa {
		if pa[i] != pb[i] {
			if pa[i] < pb[i] {
				return -1
			}
			return 1
		}
	}
	return 0
}

func versionNumbers(v string) [3]int {
	v = strings.TrimPrefix(v, "v")
	v, _, _ = strings.Cut(v, "+")
	v, _, _ = strings.Cut(v, "-")
	var out [3]int
	for i, s := range strings.SplitN(v, ".", 3) {
		out[i], _ = strconv.Atoi(s)
	}
	return out
}

// runningTooOld says whether this Glossa is older than min. A development build (0.0.0-dev) is never too old.
func runningTooOld(min string) bool {
	v := core.Version
	if strings.Contains(v, "-dev") || v == "" {
		return false
	}
	return CompareVersion(v, min) < 0
}

// CheckOptions say what a check allows.
type CheckOptions struct {
	// BuiltIn lets the plugin use one of the built-in ids (only Glossa's own embedded plugins do).
	BuiltIn bool
}

// Validate lists in plain words what is wrong with a manifest. Files are not looked at. The checks are in the
// Rust core (core/src/manifest.rs).
func (m Manifest) Validate(o CheckOptions) []string {
	r := coreCheck(coreRequest{Op: "manifest", Manifest: &m, BuiltIn: o.BuiltIn, Version: core.Version,
		CiteReserved: cite.ReservedPrefix(m.ID), CiteOffer: cite.CanOffer(m.ID)})
	if r.Failed {
		return []string{r.problem()}
	}
	return r.Problems
}

func isBuiltIn(id string) bool { return slices.Contains(BuiltInIDs, id) }

// safeFileName accepts a relative path with no "..", no drive and no leading slash.
func safeFileName(f string) bool {
	if f == "" || strings.ContainsAny(f, "\\:\x00") || strings.HasPrefix(f, "/") {
		return false
	}
	for _, p := range strings.Split(f, "/") {
		if p == "" || p == "." || p == ".." {
			return false
		}
	}
	return true
}

// canWrite says whether the plugin's commands count as writing: it has a permission that can change the library.
func (m Manifest) canWrite() bool {
	for _, p := range m.Permissions {
		if slices.Contains(CommandWrites, p) {
			return true
		}
	}
	return false
}

// WritesFor says whether a command is marked as writing: it says so, or its plugin has a permission that can change
// the library (Glossa can't see what the code does, so it errs safe).
func (m Manifest) WritesFor(c Command) bool { return c.Writes || m.canWrite() }

// Report is what Check found.
type Report struct {
	Manifest    Manifest `json:"manifest"`
	Problems    []string `json:"problems" desc:"What is wrong, in plain words; empty when the plugin is fine"`
	Permissions []string `json:"permissions" desc:"What the plugin asks for, in plain words"`
	// AddsCommands is the install screen's line about the commands the plugin adds for other apps, or empty.
	AddsCommands string   `json:"adds_commands,omitempty" desc:"Says which commands it adds for other apps to run, when it adds any"`
	Dropped      []string `json:"dropped,omitempty" desc:"For a theme: what was left out of its stylesheet"`
	Theme        string   `json:"theme_css,omitempty" desc:"For a theme: the stylesheet that will be used"`
}

// OK is true when nothing is wrong.
func (r Report) OK() bool { return len(r.Problems) == 0 }

// Check validates a plugin folder and says what is wrong in plain words. It reads the manifest and its
// files, and does a trial load of the code in a runtime that has no permissions; it installs nothing and
// changes nothing. The assistant's checking tool (T53) calls it too.
func Check(dir string) Report { return CheckWith(dir, CheckOptions{}) }

// CheckWith is Check with options.
func CheckWith(dir string, o CheckOptions) Report {
	var r Report
	data, err := os.ReadFile(filepath.Join(dir, "plugin.json"))
	if err != nil {
		r.Problems = []string{"There is no plugin.json in this folder."}
		return r
	}
	m, err := ParseManifest(data)
	if err != nil {
		r.Problems = []string{err.Error()}
		return r
	}
	r.Manifest = m
	r.Problems = m.Validate(o)
	r.Permissions = DescribeManifestPerms(m)
	r.AddsCommands = DescribeCommands(m)
	if m.Kind == KindTheme {
		return checkTheme(dir, m, r)
	}
	if m.Main == "" || !safeFileName(m.Main) {
		return r
	}
	code, err := readPluginFile(dir, m.Main, MaxCodeBytes)
	if err != nil {
		r.Problems = append(r.Problems, fmt.Sprintf("The main file %s %s.", m.Main, err))
		return r
	}
	if m.Icon != "" && safeFileName(m.Icon) {
		if _, err := readPluginFile(dir, m.Icon, 256<<10); err != nil {
			r.Problems = append(r.Problems, fmt.Sprintf("The icon %s %s.", m.Icon, err))
		}
	}
	if len(r.Problems) == 0 {
		if err := TrialLoad(m, string(code)); err != nil {
			r.Problems = append(r.Problems, "The code did not load: "+err.Error())
		}
	}
	return r
}

// readPluginFile reads a file inside a plugin folder, refusing links and files over max bytes.
func readPluginFile(dir, rel string, max int64) ([]byte, error) {
	full := filepath.Join(dir, filepath.FromSlash(rel))
	st, err := os.Lstat(full)
	if err != nil {
		return nil, fmt.Errorf("is missing")
	}
	if !st.Mode().IsRegular() {
		return nil, fmt.Errorf("is not an ordinary file")
	}
	if st.Size() > max {
		return nil, fmt.Errorf("is bigger than %d KB", max>>10)
	}
	return os.ReadFile(full)
}
