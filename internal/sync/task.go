package sync

// The work of moving blobs is in the Rust core (core/src/sync). A piece of it is a task that stops whenever it needs a file in
// the synced copy; this drives it, doing what it asks through the transport.

import (
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"strings"
)

const (
	taskDone    = 0
	taskList    = 1
	taskRead    = 2
	taskCreate  = 3
	taskRemove  = 4
	taskAdvance = 5
	taskStopped = 255

	replyOK       = 0
	replyNotExist = 1
	replyExists   = 2
	replyFailed   = 3
)

type taskSpec struct {
	Work  string `json:"work"`
	SHA   string `json:"sha,omitempty"`
	Path  string `json:"path,omitempty"`
	Dir   string `json:"dir,omitempty"`
	Chunk int    `json:"chunk,omitempty"`
	Limit int64  `json:"limit,omitempty"`
}

// run does one task to its end. data is an upload's bytes when it has no file; advance, which may be nil, is told how many
// plain bytes were handled.
func (e *Engine) run(ctx context.Context, spec taskSpec, data []byte, advance func(int64)) ([]byte, error) {
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, err
	}
	task, ok := newCoreTask(raw, e.key, data)
	if !ok {
		return nil, fmt.Errorf("sync: could not start %s", spec.Work)
	}
	defer task.free()
	var status byte
	var body []byte
	var failed error // the transport's own error, which the task only knows happened
	for {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		out := task.step(status, body)
		if len(out) < 5 {
			return nil, errors.New("sync: the core gave no answer")
		}
		op, n := out[0], int(binary.LittleEndian.Uint32(out[1:5]))
		name, rest := string(out[5:5+n]), out[5+n:]
		status, body = replyOK, nil
		switch op {
		case taskDone:
			return rest, nil
		case taskStopped:
			if name == "host" && failed != nil {
				return nil, failed
			}
			return nil, taskError(name, string(rest))
		case taskList:
			var es []Entry
			es, err = e.t.List(ctx, name)
			if err == nil {
				files := [][2]any{}
				for _, en := range es {
					if !en.Dir {
						files = append(files, [2]any{en.Name, en.Size})
					}
				}
				body, err = json.Marshal(files)
			}
		case taskRead:
			body, err = e.t.Read(ctx, name)
		case taskCreate:
			err = e.t.Create(ctx, name, rest)
		case taskRemove:
			err = e.t.Remove(ctx, name)
		case taskAdvance:
			if advance != nil {
				advance(int64(binary.LittleEndian.Uint64(rest)))
			}
			err = nil
		default:
			return nil, fmt.Errorf("sync: the core asked for something unknown (%d)", op)
		}
		switch {
		case err == nil:
		case errors.Is(err, ErrNotExist):
			status, body = replyNotExist, nil
		case errors.Is(err, ErrExists):
			status, body = replyExists, nil
		default:
			status, body, failed = replyFailed, nil, err
		}
	}
}

// taskError turns what a task stopped with into this package's errors, with the words they always had.
func taskError(code, detail string) error {
	switch code {
	case "missing":
		return fmt.Errorf("%w: %s", ErrMissingFile, detail)
	case "corrupt":
		return fmt.Errorf("%w: %s", ErrCorrupt, detail)
	case "refused": // "<why> <what>", why as open numbers it
		why, what, _ := strings.Cut(detail, " ")
		var n uint32
		fmt.Sscan(why, &n)
		return fmt.Errorf("%w: %s", refusedError(n), what)
	case "changed":
		return errChanged
	case "disk_full":
		return fmt.Errorf("%w: %s", ErrDiskFull, detail)
	case "no_file":
		return fmt.Errorf("%w: %s", fs.ErrNotExist, detail)
	}
	return errors.New(detail)
}
