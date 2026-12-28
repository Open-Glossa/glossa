package reader

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/xml"
	"io"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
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

const maxClips = 20000

func (s *service) narrationCmd(ctx context.Context, env *command.Env, p SectionParams) (Narration, error) {
	e, err := s.openNarrated(ctx, env, p.BookParams)
	if err != nil {
		return Narration{}, err
	}
	defer e.Close()
	if p.Section < 1 || p.Section > len(e.spine) {
		return Narration{}, command.Errorf("not_found", "the book has %d sections", len(e.spine))
	}
	out := Narration{Section: p.Section, Clips: []NarrationClip{}}
	it := e.spine[p.Section-1]
	if it.overlay == "" {
		return out, nil
	}
	b, err := e.read(it.overlay)
	if err != nil {
		return Narration{}, unreadable(err)
	}
	out.Clips = e.clips(b, it.overlay, it.path)
	return out, nil
}

// clips reads a SMIL document's <par>s that read the chapter at page. <seq>s only group them, so document order is
// reading order. A clip with no element, no recording in the book or an unreadable time is left out.
func (e *epub) clips(smil []byte, base, page string) []NarrationClip {
	d := xml.NewDecoder(bytes.NewReader(smil))
	out := []NarrationClip{}
	var text, audio, begin, end string
	for len(out) < maxClips {
		tok, err := d.Token()
		if err != nil {
			break
		}
		switch t := tok.(type) {
		case xml.StartElement:
			switch t.Name.Local {
			case "par":
				text, audio, begin, end = "", "", "", ""
			case "text":
				text = xmlAttr(t, "src")
			case "audio":
				audio, begin, end = xmlAttr(t, "src"), xmlAttr(t, "clipBegin"), xmlAttr(t, "clipEnd")
			}
		case xml.EndElement:
			if t.Name.Local != "par" {
				continue
			}
			_, id, _ := strings.Cut(text, "#")
			file := resolve(base, audio)
			from, ok1 := clockValue(begin, 0)
			to, ok2 := clockValue(end, 0)
			if id == "" || audio == "" || !ok1 || !ok2 || !strings.EqualFold(resolve(base, text), page) || e.audio[strings.ToLower(file)] == "" {
				continue
			}
			out = append(out, NarrationClip{ID: bookID(id), Audio: file, Begin: from, End: to})
		}
	}
	return out
}

func xmlAttr(t xml.StartElement, name string) string {
	for _, a := range t.Attr {
		if a.Name.Local == name {
			return a.Value
		}
	}
	return ""
}

// clockValue reads a SMIL clock value in seconds: "1:02:03.5", "02:03", "12.5s", "3min", "1h", "200ms" or "12".
func clockValue(v string, empty float64) (float64, bool) {
	v = strings.TrimSpace(v)
	if v == "" {
		return empty, true
	}
	unit := 1.0
	for _, u := range []struct {
		suffix  string
		seconds float64
	}{{"ms", 0.001}, {"min", 60}, {"h", 3600}, {"s", 1}} {
		if rest, ok := strings.CutSuffix(v, u.suffix); ok {
			v, unit = rest, u.seconds
			break
		}
	}
	total := 0.0
	for _, part := range strings.Split(v, ":") {
		n, err := strconv.ParseFloat(part, 64)
		if err != nil || n < 0 {
			return 0, false
		}
		total = total*60 + n
	}
	return total * unit, true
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
	e, err := s.openNarrated(ctx, env, p.BookParams)
	if err != nil {
		return NarrationChunk{}, err
	}
	defer e.Close()
	// Only what the book itself lists as a recording is served.
	media := e.audio[strings.ToLower(p.Path)]
	f := e.files[strings.ToLower(p.Path)]
	if media == "" || f == nil {
		return NarrationChunk{}, command.Errorf("not_found", "the book has no such recording")
	}
	size := int64(f.UncompressedSize64)
	if size > maxEntry*4 {
		return NarrationChunk{}, command.Errorf("failed", "the recording is too large to play")
	}
	if p.Offset < 0 || p.Offset > size {
		return NarrationChunk{}, command.Errorf("bad_params", "offset %d is outside the recording (%d bytes)", p.Offset, size)
	}
	rc, err := f.Open()
	if err != nil {
		return NarrationChunk{}, unreadable(err)
	}
	defer rc.Close()
	if _, err := io.CopyN(io.Discard, rc, p.Offset); err != nil {
		return NarrationChunk{}, unreadable(err)
	}
	buf := make([]byte, min(int64(maxChunk), size-p.Offset))
	if _, err := io.ReadFull(rc, buf); err != nil {
		return NarrationChunk{}, unreadable(err)
	}
	return NarrationChunk{Type: media, FileChunk: FileChunk{Size: size, Offset: p.Offset,
		Data: base64.StdEncoding.EncodeToString(buf), EOF: p.Offset+int64(len(buf)) >= size}}, nil
}

func (s *service) openNarrated(ctx context.Context, env *command.Env, p BookParams) (*epub, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return nil, err
	}
	if b.file.Format != "epub" {
		return nil, command.Errorf("bad_params", "only EPUB books can be narrated")
	}
	e, err := openEPUB(b.file.Path)
	if err != nil {
		return nil, unreadable(err)
	}
	return e, nil
}
