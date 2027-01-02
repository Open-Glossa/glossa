package reader

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Narrated EPUBs (EPUB 3.3 Media Overlays): a chapter's manifest item names a SMIL document whose <par>s each pair an
// element of the chapter with a clip of a recording inside the book. Glossa plays the recording and marks the element.

// NarrationClip is one stretch of a recording and the element of the text it reads.
type NarrationClip struct {
	ID    string  `json:"id" desc:"Element ID in the section's HTML"`
	Audio string  `json:"audio" desc:"The recording, for book.narration_audio"`
	Begin float64 `json:"begin" desc:"Seconds into the recording"`
	End   float64 `json:"end,omitempty" desc:"Seconds into the recording; absent for the recording's end"`
}

type Narration struct {
	Section int             `json:"section"`
	Clips   []NarrationClip `json:"clips" desc:"In reading order; empty when the section is not narrated"`
}

func (s *service) narrationCmd(ctx context.Context, env *command.Env, p SectionParams) (Narration, error) {
	file, err := s.narrated(ctx, env, p.BookParams)
	if err != nil {
		return Narration{}, err
	}
	clips, err := store.Pure[[]NarrationClip]("reader.narration", map[string]any{"path": file, "section": p.Section})
	return Narration{Section: p.Section, Clips: clips}, err
}

type NarrationAudioParams struct {
	BookParams
	Path   string `json:"path" required:"true" desc:"A clip's recording, from book.narration"`
	Offset int64  `json:"offset,omitempty" desc:"First byte to read"`
}

type NarrationChunk struct {
	FileChunk
	Type string `json:"type" desc:"The recording's media type"`
}

func (s *service) narrationAudioCmd(ctx context.Context, env *command.Env, p NarrationAudioParams) (NarrationChunk, error) {
	file, err := s.narrated(ctx, env, p.BookParams)
	if err != nil {
		return NarrationChunk{}, err
	}
	return store.Pure[NarrationChunk]("reader.audio", map[string]any{"path": file, "name": p.Path, "offset": p.Offset})
}

// narrated is the EPUB file that holds the narration.
func (s *service) narrated(ctx context.Context, env *command.Env, p BookParams) (string, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return "", err
	}
	if b.file.Format != "epub" {
		return "", command.Errorf("bad_params", "only EPUB books can be narrated")
	}
	return b.file.Path, nil
}
