package logosimport

import (
	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// SermonFolder is the folder sermons go in when they belong to no series (core/src/logos/sermons.rs).
const SermonFolder = "Sermons from Logos"

// The steps of reading Logos data, as the core takes them, for the tests of each.

func step[T any](id string, params any) (got T, err error) {
	err = corecmd.Pure("core.logos."+id, params, &got)
	return got, err
}

type converted struct {
	Markdown string `json:"markdown"`
	Plain    string `json:"plain"`
}

func convert(src string) converted {
	got, err := step[converted]("text", map[string]string{"text": src})
	if err != nil {
		panic(err)
	}
	return got
}

func ToMarkdown(src string) string { return convert(src).Markdown }
func PlainText(src string) string  { return convert(src).Plain }

func ParseRef(ref string) (verse.Range, error) {
	return step[verse.Range]("ref", map[string]string{"text": ref})
}

func mapStyle(style, colour string) (string, bool) {
	got, err := step[struct {
		Style string
		Exact bool
	}]("style", map[string]string{"style": style, "colour": colour})
	if err != nil {
		panic(err)
	}
	return got.Style, got.Exact
}

func classifyRights(rights, published string) (bool, string) {
	got, err := step[struct {
		PublicDomain bool `json:"public_domain"`
		Basis        string
	}]("rights", map[string]string{"rights": rights, "published": published})
	if err != nil {
		panic(err)
	}
	return got.PublicDomain, got.Basis
}
