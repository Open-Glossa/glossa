package sync

// The work of moving blobs is in the Rust core (core/src/sync). A piece of it is a task that stops whenever it needs a file in
// the synced copy; here it gets them through the transport.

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
				files := [][2]any{}
				for _, en := range es {
					if !en.Dir {
						files = append(files, [2]any{en.Name, en.Size})
					}
				}
				reply, err = json.Marshal(files)
			}
		case coretask.OpRead:
			reply, err = e.t.Read(ctx, name)
		case coretask.OpCreate:
			err = e.t.Create(ctx, name, body)
		case coretask.OpRemove:
			err = e.t.Remove(ctx, name)
		case coretask.OpAdvance:
			if advance != nil {
				advance(int64(binary.LittleEndian.Uint64(body)))
			}
		default:
			err = fmt.Errorf("sync: the core asked for something unknown (%d)", op)
		}
		switch {
		case err == nil:
			return coretask.OK, reply
		case errors.Is(err, ErrNotExist):
			return coretask.NotExist, nil
		case errors.Is(err, ErrExists):
			return coretask.Exists, nil
		}
		failed = err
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
	case "no_file":
		return fmt.Errorf("%w: %s", fs.ErrNotExist, detail)
	}
	return errors.New(detail)
}
