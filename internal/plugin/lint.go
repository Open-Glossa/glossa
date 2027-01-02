package plugin

import (
	"errors"
	"fmt"
	"strings"
	"time"
)

// Lint says what is wrong with a plugin's code that loading it does not show: handlers its manifest needs
// and its code does not register, and calls to parts of glossa that do not exist. It runs the code in a
// runtime with no permissions (as TrialLoad does) and touches nothing. The in-app assistant's checking tool
// shows its findings next to Check's.
func Lint(m Manifest, code string) []string {
	trial := m
	trial.Permissions = nil
	lim := DefaultLimits
	lim.Step = time.Second
	r, err := NewRuntime(trial, code, &Services{Version: "trial"}, lim)
	if err != nil {
		return nil // Check already says why it does not load
	}
	defer r.Close()
	var needed []struct{ Name, Why string }
	var unknown []string
	if askInto(&needed, "lint.needed", m) != nil || askInto(&unknown, "lint.calls", code, r.apiShape()) != nil {
		return nil
	}
	var out []string
	for _, h := range needed {
		if !r.Has(h.Name) {
			out = append(out, fmt.Sprintf("The code registers no %q handler, but %s. Add it to glossa.register({ ... }).", h.Name, h.Why))
		}
	}
	return append(out, unknown...)
}

// apiShape is what the glossa object holds: each part and the names inside it (none for a function or value).
func (r *Runtime) apiShape() map[string][]string {
	shape := map[string][]string{"version": nil, "apiVersion": nil, "pluginId": nil, "register": nil}
	for _, n := range r.glossaNames {
		part, name, inside := strings.Cut(n, ".")
		switch {
		case part == "console":
		case inside:
			shape[part] = append(shape[part], name)
		default:
			shape[part] = nil
		}
	}
	return shape
}

// SafeEntryName checks a file name from outside (a zip entry, a draft): a plain relative path inside the
// plugin folder with no "..", drive, backslash or stream name. It returns the cleaned name.
func SafeEntryName(name string) (string, error) {
	r := coreCheck(coreRequest{Op: "entryName", Name: name})
	if len(r.Lines) == 0 {
		return "", errors.New(r.problem())
	}
	return r.Lines[0], nil
}
