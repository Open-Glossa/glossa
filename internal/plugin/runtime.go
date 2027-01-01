package plugin

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Perlsowisdom/glossa/internal/safefolder"
)

// Limits keep a plugin from taking over Glossa. A plugin that goes over one is stopped.
type Limits struct {
	Step       time.Duration // one stretch of JavaScript running without waiting for anything
	Call       time.Duration // how long a call may go without finishing or showing something
	DialogWait time.Duration // how long a question may wait for the person
	MaxPending int           // how many glossa calls may be waiting at once
	MaxCode    int           // the size of the code, in bytes
}

// DefaultLimits are what installed plugins run under.
var DefaultLimits = Limits{Step: 5 * time.Second, Call: 2 * time.Minute, DialogWait: 10 * time.Minute, MaxPending: 16, MaxCode: MaxCodeBytes}

// Error is a plugin's failure, worded for the person. The stack, if any, goes to the log and not here.
type Error struct {
	Plugin  string
	Message string
	Stopped bool   // the plugin was stopped (it took too long or broke a limit)
	Code    string // the `code` the plugin's error carried (a sync plugin's not_exist, exists, folder_missing or disk_full)
	Plain   bool   // the plugin said the message is for the person (an error with plain = true): shown as it is
	Stack   string // for the log only
}

func (e *Error) Error() string {
	if e.Plain {
		return e.Message
	}
	if e.Stopped {
		return e.Plugin + ": " + e.Message
	}
	return e.Plugin + " ran into a problem: " + e.Message
}

// errTooLong is what interrupts a plugin that runs too long.
var errTooLong = errors.New("took too long")

// Runtime is one plugin's JavaScript runtime. It runs on its own goroutine, takes work from a job queue, and
// reaches the outside only through the glossa object (api.go).
type Runtime struct {
	m     Manifest
	perms Perms
	svc   *Services
	lim   Limits

	eng  jsEngine
	jobs chan func()
	quit chan struct{}
	done chan struct{}
	ctx  context.Context
	stop context.CancelFunc
	wg   sync.WaitGroup // work started for the plugin that is still going

	pending    atomic.Int32
	stopOnce   sync.Once
	stoppedMsg atomic.Pointer[string]

	// Set before the plugin's goroutine starts.
	funcs       []hostFunc // the glossa object's functions, by number
	glossaNames []string   // and their names

	// Set on the plugin's goroutine.
	calls    map[int]func(ok bool, outcome []byte) // handler calls that have not ended
	callID   int
	promises int
	netc     *netClient
	authc    *authClient       // the sign-in (glossa.auth), made when first used
	held     held              // data held for a sync plugin's calls (apis_syncfolder.go)
	folder   safefolder.Opener // the chosen folder, kept between calls (T83)

	mu    sync.Mutex
	names map[string]bool // the handlers the plugin registered

	curMu sync.Mutex
	cur   *Invocation // the interactive call in progress, if any (only one at a time)
	// active is the call whose JavaScript is running right now. Only the plugin's goroutine touches it. A person-started
	// call and a command call can overlap, so "is a person using the plugin" is asked of this call and not of the runtime.
	active *Invocation
	dlg    map[int]dialogWaiter
	dlgID  int
	cfm    map[int]chan string // confirmations waiting for the person (bookfile_confirm.go)
}

type dialogWaiter struct {
	promise int
	inv     *Invocation // the call that asked: the answer continues it
}

// NewRuntime loads a plugin's code and returns it ready to be called. A plugin that does not load, or
// takes too long to load, is an error.
func NewRuntime(m Manifest, code string, svc *Services, lim Limits) (*Runtime, error) {
	if lim.MaxCode > 0 && len(code) > lim.MaxCode {
		return nil, fmt.Errorf("the code is %d KB, and %d KB is the most", len(code)>>10, lim.MaxCode>>10)
	}
	perms, err := NewPerms(m.Permissions)
	if err != nil {
		return nil, err
	}
	if svc == nil {
		svc = &Services{}
	}
	if m.Kind == KindSync {
		// A sync plugin sees encrypted files and their names, never the person's items, whatever its files say.
		for k := range perms.kinds {
			if coreCheck(coreRequest{Op: "perm", Perm: k}).SyncRefused {
				delete(perms.kinds, k)
			}
		}
		svc.Items, svc.Links = nil, nil
	}
	ctx, cancel := context.WithCancel(context.Background())
	r := &Runtime{m: m, perms: perms, svc: svc, lim: lim, jobs: make(chan func(), 64),
		quit: make(chan struct{}), done: make(chan struct{}), ctx: ctx, stop: cancel, names: map[string]bool{}, dlg: map[int]dialogWaiter{}, calls: map[int]func(bool, []byte){}}
	r.installGlossa()
	r.eng, err = newEngine(r.host, jsSpec{Consts: map[string]any{"version": svc.Version, "apiVersion": APIVersion, "pluginId": m.ID}, Funcs: r.glossaNames}, lim.Step)
	if err != nil {
		cancel()
		return nil, err
	}
	go r.loop()
	loaded := make(chan error, 1)
	if !r.post(func() { loaded <- r.load(code) }) {
		return nil, errors.New("the runtime did not start")
	}
	select {
	case err := <-loaded:
		if err != nil {
			r.Close()
			return nil, err
		}
	case <-r.done:
		r.Close()
		return nil, r.stoppedError()
	}
	return r, nil
}

// load runs on the plugin's goroutine.
func (r *Runtime) load(code string) error {
	// QuickJS reads the code as a C string.
	if strings.IndexByte(code, 0) >= 0 {
		return r.faultError(jsFault{Message: "SyntaxError: the code has a zero byte in it"})
	}
	return r.jsError(r.eng.load(r.m.ID+".js", code))
}

func (r *Runtime) loop() {
	defer close(r.done)
	defer r.eng.close()
	for {
		select {
		case job := <-r.jobs:
			r.exec(job)
		case <-r.quit:
			return
		}
	}
}

// exec runs one job under the time limit. A panic in Glossa's own code for the plugin stops the plugin; it
// never reaches the rest of Glossa.
func (r *Runtime) exec(job func()) {
	timer := time.AfterFunc(r.lim.Step, func() { r.eng.interrupt(true) })
	defer func() {
		timer.Stop()
		r.eng.interrupt(false)
		if p := recover(); p != nil {
			r.svc.logf("error", r.m.ID, "internal error: %v", p)
			r.Stop("ran into a problem")
		}
	}()
	job()
}

// post queues a job for the plugin's goroutine. It reports false once the runtime has stopped.
func (r *Runtime) post(job func()) bool {
	select {
	case <-r.quit:
		return false
	default:
	}
	select {
	case r.jobs <- job:
		return true
	case <-r.quit:
		return false
	}
}

// Stop ends the plugin with a reason to show ("took too long"). Calls waiting on it fail with that reason.
func (r *Runtime) Stop(reason string) {
	r.stopOnce.Do(func() {
		r.stoppedMsg.Store(&reason)
		r.stop()
		r.eng.interrupt(true)
		close(r.quit)
	})
}

// Close stops the runtime and waits for its goroutine and the work started for it to end.
func (r *Runtime) Close() {
	r.Stop("closed")
	r.stoppedMsg.Store(ptr("closed"))
	<-r.done
	r.wg.Wait()
	if r.netc != nil {
		r.netc.idleClose()
	}
}

func ptr[T any](v T) *T { return &v }

// Stopped says why the plugin was stopped, or "" while it runs.
func (r *Runtime) Stopped() string {
	if p := r.stoppedMsg.Load(); p != nil {
		return *p
	}
	return ""
}

func (r *Runtime) name() string {
	if r.m.Name != "" {
		return r.m.Name
	}
	return r.m.ID
}

func (r *Runtime) stoppedError() error {
	why := r.Stopped()
	if why == "" {
		why = "stopped"
	}
	if why == "took too long" || strings.HasPrefix(why, "used too many") {
		return &Error{Plugin: r.name(), Message: "Stopped: " + why, Stopped: true}
	}
	return &Error{Plugin: r.name(), Message: "Stopped: " + why, Stopped: true}
}

// jsError turns how running the plugin ended into an Error, stopping the plugin when it was interrupted.
func (r *Runtime) jsError(ran jsRan) error {
	if ran.Lost {
		r.Stop("ran into a problem")
		return r.stoppedError()
	}
	if ran.Interrupted {
		if r.Stopped() == "" {
			r.Stop("took too long")
		}
		return r.stoppedError()
	}
	if ran.Fault != nil {
		return r.faultError(*ran.Fault)
	}
	return nil
}

// faultError words a thrown error or a rejected promise's reason. The stack is kept for the log only.
func (r *Runtime) faultError(f jsFault) error {
	r.svc.logf("error", r.m.ID, "%s", firstNonEmpty(f.Stack, f.Message))
	return &Error{Plugin: r.name(), Message: oneLine(f.Message, 200), Stack: f.Stack, Plain: f.Plain, Code: f.Code}
}

func oneLine(s string, max int) string {
	s = strings.Join(strings.Fields(s), " ")
	if r := []rune(s); len(r) > max {
		return string(r[:max]) + "…"
	}
	return s
}

// Has tells whether the plugin registered a handler of that name.
func (r *Runtime) Has(name string) bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.names[name]
}

// async starts work off the plugin's goroutine and returns a promise that settles on it. Work that waits
// (the network, files, the library) goes through here. At most MaxPending are waiting at once; past that
// the plugin is stopped.
func (r *Runtime) async(work func(ctx context.Context) (any, error)) jsValue {
	owner := r.active
	if int(r.pending.Add(1)) > r.lim.MaxPending {
		r.pending.Add(-1)
		r.Stop("used too many waiting calls")
		return jsRejected{Message: "too many calls are waiting"}
	}
	promise := r.newPromise()
	r.wg.Add(1)
	go func() {
		defer r.wg.Done()
		v, err := catching(func() (any, error) { return work(r.ctx) })
		r.post(func() {
			r.pending.Add(-1)
			r.as(owner, func() { r.settle(int(promise), v, err) })
		})
	}()
	return promise
}

// catching runs work off the plugin's goroutine, where what would throw in the plugin is an error.
func catching(work func() (any, error)) (v any, err error) {
	defer func() {
		if p := recover(); p != nil {
			t, ok := p.(*jsThrow)
			if !ok {
				panic(p)
			}
			err = errors.New(t.Message)
		}
	}()
	return work()
}

func (r *Runtime) newPromise() jsPromise {
	r.promises++
	return jsPromise(r.promises)
}

// settle settles a promise with v, or with err. It runs on the plugin's goroutine.
func (r *Runtime) settle(promise int, v any, err error) {
	var raw []byte
	if err == nil {
		raw, err = json.Marshal(v)
	}
	ok := err == nil
	if !ok {
		raw, _ = json.Marshal(errorFault(err))
	}
	// What the plugin does with the answer may run too long; any other trouble is its own promise's.
	if ran := r.eng.settle(promise, ok, raw); ran.Interrupted || ran.Lost {
		_ = r.jsError(ran)
	}
}

// as runs fn (and the promise callbacks it triggers) on behalf of inv. It runs on the plugin's goroutine.
func (r *Runtime) as(inv *Invocation, fn func()) {
	prev := r.active
	r.active = inv
	defer func() { r.active = prev }()
	fn()
}

// person is the call the person started, when the JavaScript running now belongs to one; nil for a command or for
// anything not tied to a call. It runs on the plugin's goroutine.
func (r *Runtime) person() *Invocation {
	if r.active != nil && r.active.inter {
		return r.active
	}
	return nil
}

// Event is something that happens during a call.
type Event struct {
	Kind    string          // "notice", "dialog", "confirm" or "done"
	Text    string          // the notice
	Dialog  *DialogRequest  // a question for the person
	Confirm *ConfirmRequest // OpenGlossa's own question about a personal copy (books.file)
	Result  json.RawMessage // what the handler returned, for "done"
	Err     error           // set with "done" when the handler failed
}

// Invocation is one call of a handler. The caller reads its events with Next until "done".
type Invocation struct {
	r      *Runtime
	events chan Event
	inter  bool
}

// Start calls the handler with arg (JSON). An interactive call may show notices and ask questions; any
// other may not (its notices are kept, its questions are refused). Only one interactive call runs at a time.
func (r *Runtime) Start(name string, arg any, interactive bool) (*Invocation, error) {
	return r.StartArgs(name, []any{arg}, interactive)
}

// StartArgs is Start for a handler that takes several arguments (command(id, args, context)).
func (r *Runtime) StartArgs(name string, args []any, interactive bool) (*Invocation, error) {
	if why := r.Stopped(); why != "" {
		return nil, r.stoppedError()
	}
	raws := make([]json.RawMessage, len(args))
	for i, a := range args {
		raw, err := json.Marshal(a)
		if err != nil {
			return nil, err
		}
		raws[i] = raw
	}
	inv := &Invocation{r: r, events: make(chan Event, 64), inter: interactive}
	if interactive {
		r.curMu.Lock()
		if r.cur != nil {
			r.curMu.Unlock()
			return nil, &Error{Plugin: r.name(), Message: "it is busy with something else. Try again in a moment."}
		}
		r.cur = inv
		r.curMu.Unlock()
	}
	if !r.post(func() { r.run(inv, name, raws) }) {
		inv.release()
		return nil, r.stoppedError()
	}
	return inv, nil
}

func (inv *Invocation) release() {
	if !inv.inter {
		return
	}
	inv.r.curMu.Lock()
	if inv.r.cur == inv {
		inv.r.cur = nil
	}
	inv.r.curMu.Unlock()
}

// run executes on the plugin's goroutine.
func (r *Runtime) run(inv *Invocation, name string, raws []json.RawMessage) {
	finish := func(out json.RawMessage, err error) {
		if r.m.Kind != KindSync {
			r.held.clear() // files held for this call (a download, a file read) are let go of when it ends
		}
		inv.release()
		inv.events <- Event{Kind: "done", Result: out, Err: err}
	}
	r.callID++
	number := r.callID
	r.calls[number] = func(ok bool, outcome []byte) {
		if ok {
			finish(outcome, nil)
			return
		}
		var f jsFault
		_ = json.Unmarshal(outcome, &f)
		finish(nil, r.faultError(f))
	}
	args, err := json.Marshal(raws)
	if err != nil {
		delete(r.calls, number)
		finish(nil, err)
		return
	}
	// Everything the handler starts, and what continues it later, belongs to this call.
	r.active = inv
	defer func() { r.active = nil }()
	ran := r.eng.call(name, args, number)
	switch {
	case ran.NoHandler:
		delete(r.calls, number)
		finish(nil, &Error{Plugin: r.name(), Message: fmt.Sprintf("it has no %q to answer with.", name)})
	case ran.Interrupted || ran.Lost || ran.Fault != nil:
		// It may have reported its end already, before it was stopped.
		if _, open := r.calls[number]; open {
			delete(r.calls, number)
			finish(nil, r.jsError(ran))
		} else {
			_ = r.jsError(ran)
		}
	}
}

// Next waits for the next event of the call. A call that shows nothing and does not finish within
// Limits.Call stops the plugin.
func (inv *Invocation) Next(ctx context.Context) (Event, error) {
	r := inv.r
	timer := time.NewTimer(r.lim.Call)
	defer timer.Stop()
	select {
	case ev := <-inv.events:
		return ev, nil
	default:
	}
	select {
	case ev := <-inv.events:
		return ev, nil
	case <-ctx.Done():
		return Event{}, ctx.Err()
	case <-timer.C:
		r.Stop("took too long")
		return Event{}, r.stoppedError()
	case <-r.done:
		select {
		case ev := <-inv.events:
			return ev, nil
		default:
		}
		return Event{}, r.stoppedError()
	}
}

// Call runs a handler to the end and returns its JSON result. Notices it makes are passed to fn when
// that is set. It cannot ask questions.
func (r *Runtime) Call(ctx context.Context, name string, arg any) (json.RawMessage, error) {
	inv, err := r.Start(name, arg, false)
	if err != nil {
		return nil, err
	}
	for {
		ev, err := inv.Next(ctx)
		if err != nil {
			return nil, err
		}
		if ev.Kind == "done" {
			return ev.Result, ev.Err
		}
	}
}

func firstNonEmpty(a, b string) string {
	if a != "" {
		return a
	}
	return b
}
