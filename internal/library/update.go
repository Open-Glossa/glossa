package library

// Edits are made by the Rust core (core/src/commands/library/edit.rs).

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
)

type UpdateItemParams struct {
	ID           string    `json:"id" required:"true" desc:"The book's id"`
	Kind         *string   `json:"kind,omitempty" desc:"e.g. book, bible, commentary, monograph, dictionary, lexicon"`
	Title        *string   `json:"title,omitempty" desc:"The title"`
	Subtitle     *string   `json:"subtitle,omitempty" desc:"The subtitle"`
	Language     *string   `json:"language,omitempty" desc:"BCP 47 tag, e.g. en or grc"`
	Year         *int      `json:"year,omitempty" desc:"The year published"`
	Publisher    *string   `json:"publisher,omitempty" desc:"The publisher"`
	Series       *string   `json:"series,omitempty" desc:"The series it belongs to"`
	SeriesNo     *string   `json:"series_no,omitempty" desc:"Its number in the series"`
	ISBN         *string   `json:"isbn,omitempty" desc:"The ISBN"`
	Authors      *[]string `json:"authors,omitempty" desc:"Replace the authors with these names, in order"`
	AddFacets    []Facet   `json:"add_facets,omitempty" desc:"Facets to put on the book"`
	RemoveFacets []Facet   `json:"remove_facets,omitempty" desc:"Facets to take off the book"`
}

func updateItem(ctx context.Context, env *command.Env, p UpdateItemParams) (Item, error) {
	params := struct {
		UpdateItemParams
		People []Person `json:"people"`
	}{UpdateItemParams: p}
	if p.Authors != nil {
		read := Meta{}
		for _, n := range *p.Authors {
			read.People = append(read.People, Person{Name: n})
		}
		m, err := extractWith("", "", &read)
		if err != nil {
			return Item{}, err
		}
		params.People = append([]Person{}, m.People...)
	}
	if _, err := coreWrite[any](ctx, env, "library.update_item", params); err != nil {
		return Item{}, err
	}
	return loadItem(ctx, env.Store, p.ID)
}
