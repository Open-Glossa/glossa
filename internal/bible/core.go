package bible

import (
	"bytes"
	"context"
	"io"
	"os"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
)

// readFiles reads source files one after another, with each one's length, for a core request.
func readFiles(files []io.Reader) ([]byte, []int, error) {
	var all bytes.Buffer
	sizes := make([]int, 0, len(files))
	for _, f := range files {
		n, err := all.ReadFrom(f)
		if err != nil {
			return nil, nil, err
		}
		sizes = append(sizes, int(n))
	}
	return all.Bytes(), sizes, nil
}

// finishCore reads a source and installs it as a module, both in the Rust core (core/src/bible/install.rs): the
// verses never come through Go.
func (l *Library) finishCore(ctx context.Context, o InstallOptions, source any, data []byte) (Meta, []string, error) {
	// One import writes at a time, since two of the same module would write the same file.
	l.installing.Lock()
	defer l.installing.Unlock()
	if err := ctx.Err(); err != nil {
		return Meta{}, nil, err
	}
	var r struct {
		Meta     Meta     `json:"meta"`
		Written  string   `json:"written"`
		Warnings []string `json:"warnings"`
	}
	err := biblecore.CallData(map[string]any{"op": "install", "from": source, "options": map[string]any{
		"dir": l.dir, "kind": o.Kind, "path": o.Path, "id": o.ID, "name": o.Name, "abbreviation": o.Abbreviation,
		"language": o.Language, "versification": o.Versification, "source": o.Source, "version": o.Version,
		"licence": o.Licence, "mapping_file": o.MappingFile, "mappings": o.Mappings, "replace": o.Replace,
	}}, data, &r)
	if err != nil {
		return Meta{}, nil, err
	}
	// The new file takes the old one's place only once nothing has the old one open.
	err = l.closed(r.Meta.ID, func() error {
		if err := ctx.Err(); err != nil {
			return err
		}
		path := l.path(r.Meta.ID)
		if err := release(path); err != nil {
			return err
		}
		return os.Rename(r.Written, path)
	})
	if err != nil {
		os.Remove(r.Written)
		return Meta{}, r.Warnings, err
	}
	return r.Meta, r.Warnings, nil
}
