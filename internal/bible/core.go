package bible

import (
	"bytes"
	"context"
	"io"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// coreDoc reads source files in the Rust core (core/src/bible), which gathers them into one Doc.
func coreDoc(files []string, format string) (*Doc, error) {
	return coreVerses(map[string]any{"op": "import", "files": files, "format": format}, nil)
}

// coreVerses runs a request that makes verses.
func coreVerses(request any, data []byte) (*Doc, error) {
	var r struct {
		Name     string
		Language string
		Warnings []string
		Verses   []struct {
			ID, End      verse.ID
			Text, Markup string
			Strongs      []string
		}
	}
	if err := biblecore.CallData(request, data, &r); err != nil {
		return nil, err
	}
	d := &Doc{Name: r.Name, Language: r.Language, Warnings: r.Warnings}
	for _, v := range r.Verses {
		d.Verses = append(d.Verses, Verse{ID: v.ID, End: v.End, Text: v.Text, Markup: v.Markup, Strongs: v.Strongs})
	}
	return d, nil
}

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

// finishCore runs a request that makes verses and installs them.
func (l *Library) finishCore(ctx context.Context, o InstallOptions, request any, data []byte) (Meta, []string, error) {
	if err := ctx.Err(); err != nil {
		return Meta{}, nil, err
	}
	d, err := coreVerses(request, data)
	if err != nil {
		return Meta{}, nil, err
	}
	if err := ctx.Err(); err != nil {
		return Meta{}, nil, err
	}
	return l.finish(ctx, o, d)
}
