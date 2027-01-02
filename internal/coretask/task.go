// Package coretask drives the Rust core's tasks (core/src/task): work written in Rust that stops when it needs something only
// its caller can do, such as a file in a synced folder, and goes on with the answer.
//
// Downloads are tasks too. The web version's core cannot wait for a web request, so there it asks for one and this package
// makes it; elsewhere the core makes its own requests and this package never hears of them.
package coretask

import (
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
)

// What a task asks for. The numbers are core/src/task/ffi.rs's.
const (
	opDone      = 0
	OpList      = 1
	OpRead      = 2
	OpCreate    = 3
	OpRemove    = 4
	OpAdvance   = 5
	opFetch     = 6
	OpReplace   = 7 // body is the name renamed over
	OpRemoveAll = 8
	opStopped   = 255
)

// How an ask went.
const (
	OK       = 0
	NotExist = 1
	Exists   = 2
	Failed   = 3
)

// Fault is why a task stopped.
type Fault struct{ Code, Detail string }

// Error is the detail, which for a download (code "net") is the words the interface knows.
func (f *Fault) Error() string { return f.Detail }

// Handler does what a task asks for, other than web requests. body goes with OpCreate and OpAdvance.
type Handler func(op byte, name string, body []byte) (status byte, reply []byte)

// Run does one task to its end and gives back its result. spec names the work and what it works on; key and data are for the
// work that takes them; do may be nil for a task that only downloads. A task that stops gives a *Fault.
func Run(ctx context.Context, spec any, key, data []byte, do Handler) ([]byte, error) {
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, err
	}
	t, ok := newTask(raw, key, data)
	if !ok {
		return nil, fmt.Errorf("the core could not start %s", raw)
	}
	defer t.free()
	cancel, release := t.canceller()
	cancelled := make(chan struct{})
	stop := context.AfterFunc(ctx, func() { cancel(); close(cancelled) })
	defer func() {
		if !stop() {
			<-cancelled
		}
		release()
	}()
	var status byte
	var body []byte
	for {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		out := t.step(status, body)
		if len(out) < 5 {
			return nil, errors.New("the core gave no answer")
		}
		op, n := out[0], int(binary.LittleEndian.Uint32(out[1:5]))
		name, rest := string(out[5:5+n]), out[5+n:]
		switch {
		case op == opDone:
			return rest, nil
		case op == opStopped:
			if err := ctx.Err(); err != nil {
				return nil, err
			}
			return nil, &Fault{Code: name, Detail: string(rest)}
		case op == opFetch:
			status, body = fetch(ctx, name, rest)
		case do != nil:
			status, body = do(op, name, rest)
		default:
			return nil, fmt.Errorf("the core asked for something unexpected (%d)", op)
		}
	}
}

// fetch makes the GET the web version's core asked for. what is JSON: the headers, as name and value pairs, and the most
// bytes of the body the work wants, or null for all of it. One byte more than that is read, so the core sees it was longer.
func fetch(ctx context.Context, url string, what []byte) (byte, []byte) {
	failed := func(err error) (byte, []byte) { return Failed, []byte(err.Error()) }
	var asked struct {
		Headers [][2]string
		Max     *int64
	}
	if err := json.Unmarshal(what, &asked); err != nil {
		return failed(err)
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return failed(err)
	}
	for _, p := range asked.Headers {
		req.Header.Set(p[0], p[1])
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return failed(err)
	}
	defer res.Body.Close()
	out := binary.LittleEndian.AppendUint32(nil, uint32(res.StatusCode))
	out = binary.LittleEndian.AppendUint64(out, uint64(res.ContentLength))
	var body io.Reader = res.Body
	if asked.Max != nil {
		body = io.LimitReader(res.Body, *asked.Max+1)
	}
	got, err := io.ReadAll(body)
	if err != nil {
		return failed(err)
	}
	return OK, append(out, got...)
}
