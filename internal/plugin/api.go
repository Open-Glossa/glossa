package plugin

import (
	"context"
	"fmt"
	"strings"
	"time"
)

// Services is what a plugin's glossa object reaches. Anything left nil is unavailable to the plugin.
type Services struct {
	// Version is the running Glossa's version (glossa.version, and the User-Agent).
	Version string
	// Log gets what the plugin logs and what goes wrong in it. Secrets never reach it (see logf).
	Log func(level, plugin, msg string)
	// Notice gets a notice the plugin made outside any call the person started.
	Notice func(plugin, text string)
	// Changed is called when the plugin says its state changed (glossa.ui.stateChanged), so menu entries that
	// depend on ready() are asked again.
	Changed func(plugin string)
	// Secrets that must never appear in a log line (the plugin's key, say).
	Redact func() []string

	// Open shows a place in Glossa's window (glossa.ui.open). The plugin host calls it only while the person is using the plugin.
	Open func(ctx context.Context, target map[string]any) error
	// OpenBrowser opens an address in the person's web browser (the sign-in page). Without it a plugin cannot sign in.
	OpenBrowser func(ctx context.Context, url string) error
	// sharedClient is OpenGlossa's own sign-in client, set for the one plugin that may use it.
	sharedClient *oauthClient
	// OAuth tunes the sign-in (tests make the waits short).
	OAuth OAuthConfig

	Items     Items
	Books     Books
	Text      Text
	BookFiles BookFiles
	// FileAllow remembers the personal copies the person said "Always" to (books.file). Without it every personal copy is asked about.
	FileAllow FileAllow
	// ConfirmFile answers the confirmation about a personal copy instead of the person (tests only). It returns a Choice.
	ConfirmFile func(ctx context.Context, req ConfirmRequest) string
	Links       Links
	Settings    Settings
	Secret      Secret
	Folder      Folder
	Net         NetConfig
}

// logf logs one line with any secret taken out of it.
func (s *Services) logf(level, plugin, format string, a ...any) {
	if s == nil || s.Log == nil {
		return
	}
	msg := fmt.Sprintf(format, a...)
	if s.Redact != nil {
		for _, secret := range s.Redact() {
			if len(secret) >= 4 {
				msg = strings.ReplaceAll(msg, secret, "•••")
			}
		}
	}
	s.Log(level, plugin, msg)
}

// hostFunc is one function of the glossa object.
type hostFunc func(call jsCall) jsValue

// define adds a function to the glossa object: "name", "part.name", or "console.name".
func (r *Runtime) define(name string, fn hostFunc) {
	r.glossaNames = append(r.glossaNames, name)
	r.funcs = append(r.funcs, fn)
}

// host is what the engine calls: a function of the glossa object, or one of the engine's own reports.
func (r *Runtime) host(function int, c jsCall) jsValue {
	switch function {
	case fnRegister:
		names, _ := hostArg[[]string](c, 0)
		r.mu.Lock()
		for _, n := range names {
			r.names[n] = true
		}
		r.mu.Unlock()
		return nil
	case fnDone:
		number, _ := hostArg[int](c, 0)
		if done := r.calls[number]; done != nil {
			delete(r.calls, number)
			done(c.Bool(1), []byte(c.Str(2)))
		}
		return nil
	}
	if r.Stopped() != "" {
		panic(&jsThrow{jsFault: jsFault{Message: "This plugin was stopped."}})
	}
	return r.funcs[function](c)
}

// installGlossa builds the list of the glossa object's functions and console's. The engine makes the frozen
// objects from it (with glossa.register, version, apiVersion and pluginId). The glossa object holds one function
// for every capability; the ones a plugin did not declare throw "This plugin didn't ask for ...", and api_test
// checks that glossa.d.ts lists exactly these.
func (r *Runtime) installGlossa() {
	r.define("log", func(call jsCall) jsValue {
		r.svc.logf("info", r.m.ID, "%s", joinArgs(call))
		return nil
	})
	r.define("ui.notice", r.uiNotice)
	r.define("ui.dialog", r.uiDialog)
	r.define("ui.open", r.uiOpen)
	r.define("ui.stateChanged", func(jsCall) jsValue {
		if r.svc.Changed != nil {
			r.svc.Changed(r.m.ID)
		}
		return nil
	})

	r.installServices()
	r.installAuth()

	for _, level := range []string{"log", "info", "warn", "error", "debug"} {
		lv := level
		r.define("console."+lv, func(call jsCall) jsValue {
			r.svc.logf(lv, r.m.ID, "%s", joinArgs(call))
			return nil
		})
	}
}

func joinArgs(call jsCall) string {
	parts := make([]string, call.Len())
	for i := range parts {
		parts[i] = call.Str(i)
	}
	return oneLine(strings.Join(parts, " "), 2000)
}

// TrialLoad loads a plugin's code in a runtime with no permissions, to see that it starts. Its calls to
// glossa can only throw, so it touches nothing.
func TrialLoad(m Manifest, code string) error {
	m.Permissions = nil
	lim := DefaultLimits
	lim.Step = time.Second
	r, err := NewRuntime(m, code, &Services{Version: "trial"}, lim)
	if err != nil {
		return err
	}
	r.Close()
	return nil
}
