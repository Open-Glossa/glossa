package plugin

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
)

// The only commands a plugin's items permissions reach. There is no delete, restore or purge here, and
// nothing in the bin is touched: a deleted item reads as "in the bin" and is left alone.
var (
	itemsReadCommands = map[string]bool{"note.list": true, "note.get": true, "document.list": true, "document.get": true, "highlight.list": true, "library.items": true, "highlight.export": true}
	// note.move is only reached through items.update with a passage: it attaches a note to other verses or frees it.
	// The commands behind items.changeHighlight and items.binHighlight, reached only with the highlights.edit permission.
	highlightEditCommands = map[string]bool{"highlight.update": true, "highlight.set_note": true, "highlight.delete": true}
	itemsWriteCommands    = map[string]bool{"note.create": true, "note.update": true, "note.move": true, "document.create": true, "document.update": true, "highlight.import": true}
)

// The most links, notes or highlights one listing gives, and the most of one body.
const (
	maxItemList = 500
	maxBodySize = 2 << 20
)

// askCore does one of a plugin's calls. What commands it takes and what the plugin gets back are decided in the Rust
// core (core/src/plugin_items.rs and plugin_books.rs), which asks for one command at a time; run does each, and holds
// the plugin to what it may run.
func askCore(run func(cmd string, params json.RawMessage) (any, error), name string, args ...any) (any, error) {
	request := coreRequest{Op: "items", Name: name, Args: args}
	var failures []error
	// A list of highlights is the longest call: the list, then the notes of up to 20 books.
	for range 40 {
		reply := coreCheck(request)
		switch {
		case reply.Failed:
			return nil, errors.New("OpenGlossa could not do that")
		case reply.FailedAt != nil && *reply.FailedAt < len(failures):
			return nil, failures[*reply.FailedAt]
		case reply.Error != "":
			return nil, errors.New(reply.Error)
		case reply.Call == nil:
			var out any
			if len(reply.Value) > 0 {
				if err := json.Unmarshal(reply.Value, &out); err != nil {
					return nil, err
				}
			}
			return out, nil
		}
		v, err := run(reply.Call.Command, reply.Call.Params)
		failures = append(failures, err)
		if err != nil {
			request.Ran = append(request.Ran, map[string]any{"err": err.Error()})
		} else {
			request.Ran = append(request.Ran, map[string]any{"ok": v})
		}
	}
	return nil, errors.New("OpenGlossa could not do that")
}

// askItems is askCore for glossa.items and glossa.reading, whose commands run through runItem.
func (r *Runtime) askItems(ctx context.Context, name string, args ...any) (any, error) {
	return askCore(func(cmd string, data json.RawMessage) (any, error) {
		cctx := ctx
		if cmd == "book.set_place" {
			cctx = withActor(ctx, r.m.ID)
		}
		params, err := goValues(data)
		if err != nil {
			return nil, err
		}
		return r.runItem(cctx, cmd, params)
	}, name, args...)
}

// runItem runs one allowed command and returns its result as plain JSON values.
func (r *Runtime) runItem(ctx context.Context, cmd string, params any) (any, error) {
	if !itemsReadCommands[cmd] && !itemsWriteCommands[cmd] && !readingCommands[cmd] && !highlightEditCommands[cmd] {
		return nil, fmt.Errorf("that is not something a plugin may do")
	}
	if highlightEditCommands[cmd] && !r.perms.Has(PermHighlightsEdit) {
		return nil, fmt.Errorf("that is not something a plugin may do")
	}
	if r.svc.Items == nil {
		return nil, fmt.Errorf("there is no library open")
	}
	out, err := r.svc.Items.Run(ctx, cmd, params)
	if err != nil {
		return nil, err
	}
	var v any
	if err := json.Unmarshal(out, &v); err != nil {
		return nil, err
	}
	return v, nil
}

// goValues reads a command's parameters as the values Go code would write: a whole number as an int.
func goValues(data []byte) (map[string]any, error) {
	dec := json.NewDecoder(bytes.NewReader(data))
	dec.UseNumber()
	var out map[string]any
	if err := dec.Decode(&out); err != nil {
		return nil, err
	}
	return whole(out).(map[string]any), nil
}

func whole(v any) any {
	switch x := v.(type) {
	case json.Number:
		if n, err := x.Int64(); err == nil {
			return int(n)
		}
		f, _ := x.Float64()
		return f
	case map[string]any:
		for k, e := range x {
			x[k] = whole(e)
		}
	case []any:
		for i, e := range x {
			x[i] = whole(e)
		}
	}
	return v
}

func obj(v any) map[string]any {
	m, _ := v.(map[string]any)
	if m == nil {
		m = map[string]any{}
	}
	return m
}

func str(v any) string { s, _ := v.(string); return s }
