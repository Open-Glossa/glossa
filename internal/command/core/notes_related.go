package core

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// note.related: the notes connected to one note or sermon, for the right sidebar's notes panel.

type NoteRelatedParams struct {
	ID    string `json:"id" required:"true" desc:"A note's or a sermon's id"`
	Limit int    `json:"limit,omitempty" desc:"Most notes in each group (default 30)"`
}

type NoteRelated struct {
	LinksTo    []Note `json:"links_to" desc:"Notes its text links to"`
	LinkedFrom []Note `json:"linked_from" desc:"Notes whose text links to it"`
	SameTags   []Note `json:"same_tags" desc:"Other notes sharing a tag with it (a sermon has none)"`
}

func noteRelated(ctx context.Context, env *command.Env, p NoteRelatedParams) (NoteRelated, error) {
	return read[NoteRelated](ctx, env, "note.related", p)
}
