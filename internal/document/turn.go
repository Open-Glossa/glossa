package document

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
)

type TurnParams struct {
	ID   string `json:"id" required:"true" desc:"The note"`
	Kind string `json:"kind" required:"true" enum:"sermon,lesson,study" desc:"What to turn it into"`
}

// turnInto makes a document from a note, in one logged change. The note's verses become the
// document's passage, its tags and folder come along, and the note itself stays as it is.
func (s *service) turnInto(ctx context.Context, env *command.Env, p TurnParams) (Document, error) {
	return write[Document](ctx, env, "note.turn_into", p)
}
