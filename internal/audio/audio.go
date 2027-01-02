// Package audio works out which Bible chapter to play and asks a plugin where its recording is. Glossa itself has no
// recordings and downloads none: plugins give addresses (see Provider), and the interface's player streams them.
package audio

import (
	"context"
	"fmt"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Register adds the recording commands.
func Register(r *command.Registry) {
	r.Add(
		command.Define("audio.available", "Say whether a plugin that adds Bible recordings is on. Asks the plugin nothing.", false,
			func(ctx context.Context, env *command.Env, _ struct{}) (Available, error) {
				return Available{On: len(providers(ctx, env, r)) > 0}, nil
			}),
		command.Define("audio.sources", "List the Bible recordings that the plugins that are on offer.", false,
			func(ctx context.Context, env *command.Env, _ struct{}) (Sources, error) {
				return listSources(ctx, env, r), nil
			}),
		command.Define("audio.chapter", "Give the address of a plugin's recording of a Bible chapter.", false,
			func(ctx context.Context, env *command.Env, p ChapterParams) (Chapter, error) {
				ref, book, ch, err := locate(p)
				if err != nil {
					return Chapter{}, err
				}
				url, credit, err := pluginChapter(ctx, env, r, p.Source, book, ch)
				if err != nil {
					return Chapter{}, err
				}
				return Chapter{Ref: ref, URL: url, Source: p.Source, Attribution: credit}, nil
			}),
	)
}

type Available struct {
	On bool `json:"on"`
}

type ChapterParams struct {
	Ref    string `json:"ref" required:"true" desc:"A passage; its first chapter is used, e.g. \"John 3\""`
	Source string `json:"source" required:"true" desc:"The recording's key, from audio.sources"`
	Step   int    `json:"step,omitempty" desc:"1 for the next chapter, -1 for the one before"`
}

type Chapter struct {
	Ref         string `json:"ref" desc:"The chapter, e.g. John 3"`
	URL         string `json:"url" desc:"The recording's address"`
	Source      string `json:"source"`
	Attribution string `json:"attribution,omitempty" desc:"The credit the plugin gave with it"`
}

// locate finds the chapter asked for after its step: its name, its book's USFM code and its number.
func locate(p ChapterParams) (ref, code string, ch int, err error) {
	r, err := verse.Parse(p.Ref)
	if err != nil {
		return "", "", 0, command.Errorf("bad_params", "%v", err)
	}
	book := r.Start.Book()
	if book > 66 {
		return "", "", 0, command.Errorf("not_found", "there is no recording of %s", r)
	}
	// The core steps through the books (core/src/command/audio.rs).
	var at struct{ Book, Chapter int }
	if err := corecmd.Pure("core.audio.step", map[string]int{"book": book, "chapter": r.Start.Chapter(), "step": p.Step}, &at); err != nil {
		return "", "", 0, err
	}
	b, _ := verse.BookByNumber(at.Book)
	return fmt.Sprintf("%s %d", b.Name, at.Chapter), bible.USFMCode(at.Book), at.Chapter, nil
}
