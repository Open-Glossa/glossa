package mcp

import (
	"context"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// Access is what the person lets an AI app do over MCP (ADR 0036). The zero value is the default:
// the app may read, and may not change anything.
type Access struct {
	AllowChanges bool `json:"allow_changes" desc:"AI apps may add to and change the library"`
	// KeepWritingPrivate keeps notes, sermons, lessons and studies out of reach, to read and to change.
	KeepWritingPrivate bool `json:"keep_writing_private" desc:"Notes, sermons, lessons and studies are kept from AI apps"`
}

// accessFile sits beside library.db, like the local API's switch, so it is never synced: each computer
// has its own apps.
const accessFile = "mcp.json"

// LoadAccess reads the person's choice from dataDir. With no file it is the default. A file that cannot
// be read or understood gives the most cautious choice, so a damaged file never opens more.
func LoadAccess(dataDir string) Access {
	b, err := os.ReadFile(filepath.Join(dataDir, accessFile))
	if errors.Is(err, fs.ErrNotExist) {
		return Access{}
	}
	var a Access
	if err != nil || json.Unmarshal(b, &a) != nil {
		return Access{KeepWritingPrivate: true}
	}
	return a
}

func saveAccess(dataDir string, a Access) error {
	b, err := json.MarshalIndent(a, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(dataDir, 0o755); err != nil {
		return err
	}
	tmp := filepath.Join(dataDir, accessFile+".tmp")
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		return err
	}
	if err := os.Rename(tmp, filepath.Join(dataDir, accessFile)); err != nil {
		os.Remove(tmp)
		return err
	}
	return nil
}

// AccessParams changes the choice; with none given the command only shows it.
type AccessParams struct {
	AllowChanges       *bool `json:"allow_changes,omitempty" desc:"Let AI apps add to and change the library"`
	KeepWritingPrivate *bool `json:"keep_writing_private,omitempty" desc:"Keep notes, sermons, lessons and studies from AI apps"`
}

// Register adds mcp.settings. It must be marked internal, so that an AI app cannot widen its own access.
func Register(r *command.Registry, dataDir string) {
	r.Add(
		command.Define("mcp.desktop.status", "Say whether Claude Desktop is on this computer and set up to use this library.", false, desktopState),
		command.Define("mcp.desktop.connect", "Add OpenGlossa to Claude Desktop's settings, so Claude can use this library. Restart Claude Desktop afterwards.", true, desktopConnect),
		command.Define("mcp.desktop.disconnect", "Take OpenGlossa out of Claude Desktop's settings.", true, desktopDisconnect),
	)
	r.Add(command.Define("mcp.settings", "Show or change what AI apps connected over MCP may do: whether they may change the library, and whether notes and sermons are kept from them.", false,
		func(_ context.Context, _ *command.Env, p AccessParams) (Access, error) {
			a := LoadAccess(dataDir)
			if p.AllowChanges == nil && p.KeepWritingPrivate == nil {
				return a, nil
			}
			if p.AllowChanges != nil {
				a.AllowChanges = *p.AllowChanges
			}
			if p.KeepWritingPrivate != nil {
				a.KeepWritingPrivate = *p.KeepWritingPrivate
			}
			return a, saveAccess(dataDir, a)
		}))
}

type accessKey struct{}

// WithAccess marks ctx as a call made by an AI app, with what it may do.
func WithAccess(ctx context.Context, a Access) context.Context {
	return context.WithValue(ctx, accessKey{}, a)
}

// accessFrom gives the access of an AI app's call; ok is false for any other caller.
func accessFrom(ctx context.Context) (a Access, ok bool) {
	a, ok = ctx.Value(accessKey{}).(Access)
	return a, ok
}

// WritingPrivate says whether this call is from an AI app that notes and sermons are kept from. Whatever
// gathers text from several places (reports) leaves them out when it is true.
func WritingPrivate(ctx context.Context) bool {
	a, ok := accessFrom(ctx)
	return ok && a.KeepWritingPrivate
}

// AILabel marks a note or sermon that an AI wrote, so it is not later taken for the person's own words.
const AILabel = "Written with AI"

// LabelAI adds AILabel to the end of text an AI wrote. Text that has it already, and empty text, are left as they are.
func LabelAI(text string) string {
	if strings.TrimSpace(text) == "" || strings.Contains(text, AILabel) {
		return text
	}
	return strings.TrimRight(text, " \t\r\n") + "\n\n*" + AILabel + "*"
}

// LabelForApp is LabelAI for a call from an AI app, and leaves any other caller's text alone.
func LabelForApp(ctx context.Context, text string) string {
	if _, ok := accessFrom(ctx); !ok {
		return text
	}
	return LabelAI(text)
}

// writtenText is the parameter that holds the person's prose in each command that saves it.
var writtenText = map[string]string{
	"note.create": "body", "note.update": "body",
	"document.create": "body", "document.update": "body",
	"highlight.set_note": "note",
}

// labelParams adds the label to the prose an AI app is about to save with command id.
func labelParams(ctx context.Context, id string, params json.RawMessage) json.RawMessage {
	field, ok := writtenText[id]
	if !ok {
		return params
	}
	var m map[string]json.RawMessage
	if json.Unmarshal(params, &m) != nil {
		return params // the command reports what is wrong
	}
	var text string
	if json.Unmarshal(m[field], &text) != nil {
		return params
	}
	b, err := json.Marshal(LabelForApp(ctx, text))
	if err != nil {
		return params
	}
	m[field] = b
	if out, err := json.Marshal(m); err == nil {
		return out
	}
	return params
}

// noWriting lists the commands that neither return nor change the person's notes and sermons: an area
// ("bible.") or one id. It is what an AI app may run while they are kept private, so a command added
// later is left out until someone has checked it and listed it here.
var noWriting = []string{
	"apibible.", "atlas.", "audio.", "bible.", "book.", "ccel.", "collection.", "csl.", "dbl.", "facet.",
	"gutenberg.", "lectionary.", "lexicon.", "library.", "licence.", "plan.", "reference.", "verse.", "word.",
	"cite.manual.", "cite.passage", "cite.render", "cite.short", "cite.source", "cite.sources", "cite.style",
	"cite.styles.", "cite.set_style",
	"search.query", "search.refs", "search.status", "search.index", "search.rebuild",
	"report.passage", "report.word", "report.topic", // their notes are left out: see WritingPrivate
	"highlight.list", "highlight.create", "highlight.update", "highlight.delete", // their notes are left out: see scrubNotes
	"list.", // likewise
	"plugin.list", "plugin.themes",
}

func keptFromWriting(id string) bool {
	for _, p := range noWriting {
		if id == p || (strings.HasSuffix(p, ".") && strings.HasPrefix(id, p)) {
			return false
		}
	}
	return true
}

// scrubNotes takes the person's own words about a highlight or a list entry out of a result.
func scrubNotes(id string, result []byte) []byte {
	if !strings.HasPrefix(id, "highlight.") && !strings.HasPrefix(id, "list.") {
		return result
	}
	var v any
	if json.Unmarshal(result, &v) != nil {
		return []byte(`{}`)
	}
	var walk func(any)
	walk = func(v any) {
		switch x := v.(type) {
		case map[string]any:
			delete(x, "note")
			for _, c := range x {
				walk(c)
			}
		case []any:
			for _, c := range x {
				walk(c)
			}
		}
	}
	walk(v)
	b, err := json.Marshal(v)
	if err != nil {
		return []byte(`{}`)
	}
	return b
}

const (
	refusedChange  = "unavailable: OpenGlossa is read-only for AI apps, so nothing was changed. The person can allow changes in OpenGlossa under Settings, Privacy. Tell them that; don't try another way."
	refusedWriting = "unavailable: the person keeps their notes and sermons private from AI apps. They can change that in OpenGlossa under Settings, Privacy. Don't try another way to get them."
)

// refusal is why an app with access a may not use a command or tool, or "" when it may.
func refusal(a Access, writes, writing bool) string {
	switch {
	case a.KeepWritingPrivate && writing:
		return refusedWriting
	case !a.AllowChanges && writes:
		return refusedChange
	}
	return ""
}
