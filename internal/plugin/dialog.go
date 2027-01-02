package plugin

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"time"
)

// A dialog is a small form a plugin asks Glossa to show: select, text, checkbox, date, and a field-mapping list.
// The plugin gives the form as data; Glossa draws it with its own controls.

// MapRow is one row of a mapping field: an outside field, and the Glossa field the person picks for it.
type MapRow struct {
	ID    string `json:"id"`
	Label string `json:"label"` // the outside field's name
	Value string `json:"value,omitempty"`
	// Options, when set, are the Glossa fields this row can be matched to, instead of the field's own list. It is
	// how a form offers each outside field only what fits it.
	Options []Option `json:"options,omitempty"`
}

// DialogField is one line of a dialog.
type DialogField struct {
	ID      string   `json:"id"`
	Type    string   `json:"type"` // select, text, checkbox, date, mapping
	Label   string   `json:"label"`
	Help    string   `json:"help,omitempty"`
	Options []Option `json:"options,omitempty"` // select; for mapping, the OpenGlossa fields to pick from
	Rows    []MapRow `json:"rows,omitempty"`    // mapping
	// EmptyLabel is what a mapping row says for "match it to nothing" (default "Don’t use").
	EmptyLabel string `json:"emptyLabel,omitempty"`
	Default    any    `json:"default,omitempty"`
	Required   bool   `json:"required,omitempty"`
}

// DialogSpec is a whole dialog.
type DialogSpec struct {
	Title  string        `json:"title"`
	Intro  string        `json:"intro,omitempty"`
	Fields []DialogField `json:"fields"`
	OK     string        `json:"ok,omitempty"`
	Cancel string        `json:"cancel,omitempty"`
}

// DialogRequest is a question for the person, with the number to answer it by.
type DialogRequest struct {
	ID   int        `json:"id"`
	Spec DialogSpec `json:"spec"`
}

// ParseDialog reads and checks a dialog. The error is in plain words.
func ParseDialog(raw []byte) (DialogSpec, error) {
	var d DialogSpec
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&d); err != nil {
		return d, fmt.Errorf("the form is not valid: %v", err)
	}
	r := coreCheck(coreRequest{Op: "dialog", Dialog: &d})
	if r.Failed || r.Error != "" {
		return d, errors.New(r.problem())
	}
	return d, nil
}

const maxReplyBytes = 64 << 10

// uiDialog is glossa.ui.dialog. It runs on the plugin's goroutine.
func (r *Runtime) uiDialog(call jsCall) jsValue {
	fail := func(msg string) jsValue { return jsRejected{Message: msg} }
	raw, err := call.JSON(0)
	if err != nil {
		return fail("the form could not be read")
	}
	spec, err := ParseDialog(raw)
	if err != nil {
		return fail(err.Error())
	}
	inv := r.person()
	if inv == nil {
		return fail("a question can only be asked while the person is using the plugin")
	}
	promise := r.newPromise()
	r.mu.Lock()
	r.dlgID++
	id := r.dlgID
	r.dlg[id] = dialogWaiter{promise: int(promise), inv: inv}
	r.mu.Unlock()
	select {
	case inv.events <- Event{Kind: "dialog", Dialog: &DialogRequest{ID: id, Spec: spec}}:
	default:
		r.takeDialog(id)
		return fail("too many things are waiting for the person")
	}
	time.AfterFunc(r.lim.DialogWait, func() { r.ReplyDialog(id, nil) })
	return promise
}

func (r *Runtime) takeDialog(id int) (dialogWaiter, bool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	w, ok := r.dlg[id]
	delete(r.dlg, id)
	return w, ok
}

// ReplyDialog answers a question the plugin asked. values is the form's answers as JSON, or nil when the
// person closed the form without answering (the plugin then gets null).
func (r *Runtime) ReplyDialog(id int, values json.RawMessage) {
	if len(values) > maxReplyBytes || !json.Valid(values) {
		values = nil
	}
	r.post(func() {
		w, ok := r.takeDialog(id)
		if !ok {
			return
		}
		r.as(w.inv, func() { r.settle(w.promise, values, nil) })
	})
}

// uiNotice is glossa.ui.notice.
func (r *Runtime) uiNotice(call jsCall) jsValue {
	text := call.Str(0)
	if msg := CheckWords("The notice", text, 200); msg != "" {
		panic(&jsThrow{jsFault: jsFault{Message: msg}, typeError: true})
	}
	if inv := r.person(); inv != nil {
		select {
		case inv.events <- Event{Kind: "notice", Text: text}:
		default: // notices never block
		}
		return nil
	}
	if r.svc.Notice != nil {
		r.svc.Notice(r.m.ID, text)
	}
	return nil
}
