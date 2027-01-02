package plugin

import (
	"context"
	"encoding/json"
	"net/http"
	"time"

	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Items runs the library commands a plugin's items permissions allow. The plugin host only ever asks for the
// commands listed in items.go; there is no delete among them.
type Items interface {
	Run(ctx context.Context, id string, params any) (json.RawMessage, error)
}

// Books adds a book to the library for a plugin (books.add). It can only add: there is nothing here that changes or removes a book.
type Books interface {
	Add(ctx context.Context, b NewBook) (AddedBook, error)
}

// Link is what a plugin remembers about one item.
type Link struct {
	Kind        string          `json:"kind"`
	ItemID      string          `json:"itemId"`
	OutsideID   string          `json:"outsideId"`
	Fingerprint string          `json:"fingerprint"`
	Extra       json.RawMessage `json:"extra"`
	UpdatedAt   int64           `json:"updatedAt"`
}

// Links keeps a plugin's links. scope is "device" or "library".
type Links interface {
	Get(ctx context.Context, scope, plugin, kind, itemID string) (*Link, error)
	List(ctx context.Context, scope, plugin, kind string) ([]Link, error)
	// ListPrefix lists the links of one kind whose item id starts with prefix.
	ListPrefix(ctx context.Context, scope, plugin, kind, prefix string) ([]Link, error)
	// Batch makes, changes and removes several links in one step: all of them, or none.
	Batch(ctx context.Context, scope, plugin string, set []Link, remove []LinkKey) error
	Set(ctx context.Context, scope, plugin string, l Link) error
	Remove(ctx context.Context, scope, plugin, kind, itemID string) error
}

// LinkKey names one link.
type LinkKey struct {
	Kind   string `json:"kind"`
	ItemID string `json:"itemId"`
}

// Settings keeps a plugin's settings as one JSON object per plugin and scope.
type Settings interface {
	Load(ctx context.Context, plugin, scope string) (map[string]json.RawMessage, error)
	Save(ctx context.Context, plugin, scope string, values map[string]json.RawMessage) error
}

// Secret is the one credential-store slot of a plugin.
type Secret struct {
	Store secrets.Store
}

// SecretName is the credential-store name of a plugin's slot.
func SecretName(plugin string) string { return "plugin." + plugin + ".secret" }

// Folder says which folder the person picked for a plugin ("" for none).
type Folder interface {
	Path(ctx context.Context, plugin string) (string, error)
}

// NetConfig tunes the network a plugin may use. Zero values are the defaults.
type NetConfig struct {
	Transport   http.RoundTripper // for tests: replaces the real network
	Rate        float64           // requests a second (default 5)
	Burst       int               // requests that may go at once (default 5)
	MaxResponse int64             // bytes (default 8 MB)
	MaxRequest  int64             // bytes (default 5 MB)
	Timeout     time.Duration     // for one request (default 30 s)
	// HostMap sends a declared host to a program on this computer, for tests: "readwise.io" -> "127.0.0.1:41234".
	// Only an address on this computer is ever used (see ParseHostMap).
	HostMap map[string]string
	// Sleep replaces the wait used for a service's Retry-After and Backoff, and Now the clock they are measured on (tests).
	Sleep func(context.Context, time.Duration) error
	Now   func() time.Time
}

// StoreLinks keeps links in library.db (the plugin_links table).
type StoreLinks struct{ Store *store.Store }

// linkRow is a Link as the core's commands give and take it: Extra is JSON text, kept as written.
type linkRow struct {
	Kind        string `json:"kind"`
	ItemID      string `json:"itemId"`
	OutsideID   string `json:"outsideId"`
	Fingerprint string `json:"fingerprint"`
	Extra       string `json:"extra"`
	UpdatedAt   int64  `json:"updatedAt"`
}

func (r linkRow) link() Link {
	return Link{Kind: r.Kind, ItemID: r.ItemID, OutsideID: r.OutsideID, Fingerprint: r.Fingerprint,
		Extra: json.RawMessage(r.Extra), UpdatedAt: r.UpdatedAt}
}

// The work is in the Rust core (core/src/commands/plugins.rs).

func (s StoreLinks) Get(ctx context.Context, scope, plugin, kind, itemID string) (*Link, error) {
	var r *linkRow
	err := s.Store.ReadCommand(ctx, "plugin.link.get", map[string]any{"scope": scope, "plugin": plugin, "kind": kind, "itemId": itemID}, &r)
	if err != nil || r == nil {
		return nil, err
	}
	l := r.link()
	return &l, nil
}

func (s StoreLinks) List(ctx context.Context, scope, plugin, kind string) ([]Link, error) {
	return s.ListPrefix(ctx, scope, plugin, kind, "")
}

func (s StoreLinks) ListPrefix(ctx context.Context, scope, plugin, kind, prefix string) ([]Link, error) {
	var rows []linkRow
	if err := s.Store.ReadCommand(ctx, "plugin.link.list", map[string]any{"scope": scope, "plugin": plugin, "kind": kind, "prefix": prefix}, &rows); err != nil {
		return nil, err
	}
	out := []Link{}
	for _, r := range rows {
		out = append(out, r.link())
	}
	return out, nil
}

// Set makes or changes a link. Another item holding the same outside id loses its link, so an outside item
// has one match.
func (s StoreLinks) Set(ctx context.Context, scope, plugin string, l Link) error {
	return s.Batch(ctx, scope, plugin, []Link{l}, nil)
}

// Batch makes, changes and removes links in one write: all of them, or none. As with Set, another item holding
// an outside id that is set here loses its link.
func (s StoreLinks) Batch(ctx context.Context, scope, plugin string, set []Link, remove []LinkKey) error {
	rows := make([]linkRow, len(set))
	for i, l := range set {
		rows[i] = linkRow{Kind: l.Kind, ItemID: l.ItemID, OutsideID: l.OutsideID, Fingerprint: l.Fingerprint, Extra: string(l.Extra)}
	}
	return s.Store.WriteCommand(ctx, "plugin.link", map[string]any{"scope": scope, "plugin": plugin, "set": rows, "remove": remove}, nil)
}

// Remove removes one link. It never touches an item.
func (s StoreLinks) Remove(ctx context.Context, scope, plugin, kind, itemID string) error {
	return s.Store.WriteCommand(ctx, "plugin.unlink", map[string]any{"scope": scope, "plugin": plugin, "kind": kind, "itemId": itemID}, nil)
}

// RemoveAll removes every link of a plugin (Settings → Plugins → Remove, when the person chooses to drop them).
func (s StoreLinks) RemoveAll(ctx context.Context, plugin string) error {
	n, err := s.CountLinks(ctx, plugin)
	if err != nil || n == 0 {
		return err
	}
	return s.Store.WriteCommand(ctx, "plugin.unlink_all", map[string]any{"plugin": plugin}, nil)
}

// CountLinks says how many links a plugin has.
func (s StoreLinks) CountLinks(ctx context.Context, plugin string) (int, error) {
	var n int
	err := s.Store.ReadCommand(ctx, "plugin.link.count", map[string]any{"plugin": plugin}, &n)
	return n, err
}

// StoreSettings keeps plugin settings in library.db: per library as "plugin.settings.<id>", per device as
// "plugin.device.<id>" (a per-device setting never syncs; see store/remote.go).
type StoreSettings struct{ Store *store.Store }

func (s StoreSettings) Load(ctx context.Context, plugin, scope string) (map[string]json.RawMessage, error) {
	var raw string
	if err := s.Store.ReadCommand(ctx, "plugin.settings.load", map[string]any{"plugin": plugin, "scope": scope}, &raw); err != nil {
		return nil, err
	}
	out := map[string]json.RawMessage{}
	if raw == "" {
		return out, nil
	}
	if err := json.Unmarshal([]byte(raw), &out); err != nil {
		return map[string]json.RawMessage{}, nil // damaged: start again
	}
	return out, nil
}

func (s StoreSettings) Save(ctx context.Context, plugin, scope string, values map[string]json.RawMessage) error {
	raw, err := json.Marshal(values)
	if err != nil {
		return err
	}
	return s.Store.WriteCommandAs(ctx, "plugin.settings", "plugin.settings.save", map[string]any{"plugin": plugin, "scope": scope, "value": string(raw)}, nil)
}

// DeleteSettings removes a plugin's settings rows (Remove).
func (s StoreSettings) DeleteSettings(ctx context.Context, plugin string) error {
	return s.Store.WriteCommandAs(ctx, "plugin.settings", "plugin.settings.delete", map[string]any{"plugin": plugin}, nil)
}
