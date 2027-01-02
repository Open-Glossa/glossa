package plugin

import (
	"context"
	"encoding/json"
	"errors"
	"regexp"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/picture"
)

// glossa.text (the text.read permission, T67a): a plugin reads a Bible passage or part of a library book. The text is the result of
// the library's own commands, and it only reaches the plugin after it has passed the licence gate that the MCP server and the local API
// use for other programs (assistant.TextGate, given to the manager as a function because the assistant package imports this one).
// With no gate there is no text: the plugin gets an error, never the unchecked text.

// ResultGate limits the result of command id (run with params) to what the licences of its sources allow, as assistant.TextGate does.
type ResultGate func(ctx context.Context, id string, params json.RawMessage, result any) (any, error)

// Text reads Bible and book text for a plugin. What it returns has been through the licence gate.
type Text interface {
	Passage(ctx context.Context, ref, bible string) (map[string]any, error)
	// Book reads one section of a book (section from 1), or, when query is set, the best matches for it inside the book.
	Book(ctx context.Context, bookID string, section int, query string) (map[string]any, error)
}

var bookIDRe = regexp.MustCompile(`^[A-Za-z0-9_.-]{1,80}$`)

// registryText reads text through the library's own commands and the gate.
type registryText struct {
	reg  *command.Registry
	env  *command.Env
	gate ResultGate
}

// NewRegistryText reads text for a plugin from the registry's commands, each result passing through gate. A nil gate gives no text.
func NewRegistryText(reg *command.Registry, env *command.Env, gate ResultGate) Text {
	return registryText{reg: reg, env: env, gate: gate}
}

// plainFail turns a command's error into one worded for the person.
func plainFail(err error) error {
	var ce *command.Error
	if errors.As(err, &ce) {
		return errors.New(ce.Message)
	}
	return err
}

// run runs a command and returns its result, as plain values, after the gate. The list of Bibles holds no text and
// is not gated.
func (t registryText) run(ctx context.Context, id string, raw json.RawMessage) (any, error) {
	switch id {
	case "bible.modules", "bible.read", "book.section", "search.query":
	default:
		return nil, errors.New("that is not something a plugin may do")
	}
	if t.gate == nil || t.reg == nil {
		return nil, errors.New("reading text is not available here")
	}
	res, err := t.reg.Run(ctx, t.env, id, raw)
	if err != nil {
		return nil, plainFail(err)
	}
	if id != "bible.modules" {
		gated, err := t.gate(ctx, id, raw, res)
		if err != nil {
			return nil, plainFail(err)
		}
		res = picture.Redact(gated)
	}
	back, err := json.Marshal(res)
	if err != nil {
		return nil, err
	}
	var tree any
	if err := json.Unmarshal(back, &tree); err != nil {
		return nil, err
	}
	return tree, nil
}

// ask is askCore for a call that reads text.
func (t registryText) ask(ctx context.Context, name string, args ...any) (map[string]any, error) {
	v, err := askCore(func(cmd string, params json.RawMessage) (any, error) { return t.run(ctx, cmd, params) }, name, args...)
	if err != nil {
		return nil, err
	}
	out, _ := v.(map[string]any)
	return out, nil
}

func (t registryText) Passage(ctx context.Context, ref, bible string) (map[string]any, error) {
	return t.ask(ctx, "text.passage", ref, bible)
}

func (t registryText) Book(ctx context.Context, id string, section int, query string) (map[string]any, error) {
	return t.ask(ctx, "text.book", id, section, query)
}

// textPassage is glossa.text.passage. It runs off the plugin's goroutine.
func (r *Runtime) textPassage(ctx context.Context, ref, bible string) (any, error) {
	if r.svc.Text == nil {
		return nil, errors.New("reading text is not available here")
	}
	return r.svc.Text.Passage(ctx, ref, bible)
}

// textBook is glossa.text.book.
func (r *Runtime) textBook(ctx context.Context, id string, opts map[string]any) (any, error) {
	if r.svc.Text == nil {
		return nil, errors.New("reading text is not available here")
	}
	var o struct {
		Section int    `json:"section"`
		Query   string `json:"query"`
	}
	if err := askInto(&o, "text.bookOptions", opts); err != nil {
		return nil, err
	}
	return r.svc.Text.Book(ctx, id, o.Section, o.Query)
}

// glossa.ui.open ------------------------------------------------------------------------------------------------------------------

// uiOpen is glossa.ui.open. Like ui.dialog it only works while the person is using the plugin (a menu entry, a button, a dialog they
// answered): a plugin cannot move Glossa's window around on its own.
func (r *Runtime) uiOpen(call jsCall) jsValue {
	t := r.argMap(call, 0)
	if r.person() == nil {
		r.throw("a place can only be opened while the person is using the plugin")
	}
	var req map[string]any
	if err := askInto(&req, "ui.open", t); err != nil {
		r.throw("%s", err.Error())
	}
	if r.svc.Open == nil {
		r.throw("there is no window to show it in")
	}
	return r.async(func(ctx context.Context) (any, error) {
		if err := r.svc.Open(ctx, req); err != nil {
			return nil, err
		}
		return nil, nil
	})
}
