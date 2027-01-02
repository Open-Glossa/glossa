package sync

// The work in the synced copy, on change files and blobs, is in the Rust core (core/src/sync). A piece of it is a task that
// stops whenever it needs a file there; here it gets them through the transport.

import (
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/coretask"
)

type taskSpec struct {
	Work  string `json:"work"`
	SHA   string `json:"sha,omitempty"`
	Path  string `json:"path,omitempty"`
	Dir   string `json:"dir,omitempty"`
	Chunk int    `json:"chunk,omitempty"`
	Limit int64  `json:"limit,omitempty"`

	// For the work on the change files (core/src/sync/folder.rs).
	Device  string            `json:"device,omitempty"`
	Name    string            `json:"name,omitempty"`
	Seq     uint64            `json:"seq,omitempty"`
	Schema  int               `json:"schema,omitempty"`
	Cursors map[string]uint64 `json:"cursors,omitempty"`
	Named   []string          `json:"named,omitempty"`
}

// run does one task to its end. data is an upload's bytes when it has no file; advance, which may be nil, is told how many
// plain bytes were handled.
func (e *Engine) run(ctx context.Context, spec taskSpec, data []byte, advance func(int64)) ([]byte, error) {
	var failed error // the transport's own error, which the task only knows happened
	out, err := coretask.Run(ctx, spec, e.key, data, func(op byte, name string, body []byte) (byte, []byte) {
		var reply []byte
		var err error
		switch op {
		case coretask.OpList:
			var es []Entry
			es, err = e.t.List(ctx, name)
			if err == nil {
				all := [][3]any{}
				for _, en := range es {
					all = append(all, [3]any{en.Name, en.Size, en.Dir})
				}
				reply, err = json.Marshal(all)
			}
		case coretask.OpRead:
			reply, err = e.t.Read(ctx, name)
		case coretask.OpCreate:
			err = e.t.Create(ctx, name, body)
		case coretask.OpRemove:
			err = e.t.Remove(ctx, name)
		case coretask.OpReplace:
			err = e.t.Replace(ctx, name, string(body))
		case coretask.OpRemoveAll:
			err = e.t.RemoveAll(ctx, name)
		case coretask.OpAdvance:
			if advance != nil {
				advance(int64(binary.LittleEndian.Uint64(body)))
			}
		default:
			err = fmt.Errorf("sync: the core asked for something unknown (%d)", op)
		}
		if err == nil {
			return coretask.OK, reply
		}
		failed = err
		switch {
		case errors.Is(err, ErrNotExist):
			return coretask.NotExist, nil
		case errors.Is(err, ErrExists):
			return coretask.Exists, nil
		}
		return coretask.Failed, nil
	})
	var f *coretask.Fault
	if errors.As(err, &f) {
		if f.Code == "host" && failed != nil {
			return nil, failed
		}
		return nil, taskError(f.Code, f.Detail)
	}
	return out, err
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
	case "newer":
		return fmt.Errorf("%w: %s", ErrNewerVersion, detail)
	case "forgotten":
		return ErrForgotten
	case "exists":
		return fmt.Errorf("%w: %s", ErrExists, detail)
	case "no_file":
		return fmt.Errorf("%w: %s", fs.ErrNotExist, detail)
	}
	return errors.New(detail)
}
