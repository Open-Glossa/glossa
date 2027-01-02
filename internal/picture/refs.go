package picture

import (
	"bytes"
	"encoding/json"
	"strings"
)

// A picture in a note or sermon is one Markdown line of its own, an image whose address names the picture by
// the SHA-256 of its bytes (ADR 0021), with the width the person dragged it to after "?w=":
//
//	![A caption](picture:5f2c...e1?w=480)
//
// The caption is the picture's text for anyone who cannot see it. "]" and "\" in it are written with a "\" before
// them. frontend/src/editor/pictures.ts reads and writes the same line.

// Ref is one picture line.
type Ref struct {
	ID      string
	Caption string
	Width   int // pixels; 0 when the picture has its natural size
}

// marker is in every text that holds a picture line, so that other texts are not sent to the core.
const marker = "](picture:"

// ParseLine reads a block that is exactly one picture line.
func ParseLine(s string) (Ref, bool) {
	if !strings.Contains(s, marker) {
		return Ref{}, false
	}
	r, err := ask[*Ref]("parse_line", map[string]any{"text": s})
	if err != nil || r == nil {
		return Ref{}, false
	}
	return *r, true
}

// Line writes a picture line.
func (r Ref) Line() string {
	line, _ := ask[string]("line", map[string]any{"picture": r})
	return line
}

// Refs lists the pictures a Markdown text uses, in order, once each line (the same picture twice is listed twice).
func Refs(md string) []Ref {
	if !strings.Contains(md, marker) {
		return nil
	}
	out, _ := ask[[]Ref]("refs", map[string]any{"text": md})
	if len(out) == 0 {
		return nil
	}
	return out
}

// IDs lists each picture a text uses once.
func IDs(md string) []string {
	seen := map[string]bool{}
	var out []string
	for _, r := range Refs(md) {
		if !seen[r.ID] {
			seen[r.ID] = true
			out = append(out, r.ID)
		}
	}
	return out
}

// Placeholder is what a picture is to anything that cannot see it: the assistant, MCP, the local API and plugins.
func (r Ref) Placeholder() string {
	if r.Caption == "" {
		return "[picture]"
	}
	return "[picture: " + r.Caption + "]"
}

// Text replaces every picture line of a Markdown text with its placeholder, "[picture: caption]". Should the core fail, it
// gives nothing, so that a picture's id never reaches what may not see it.
func Text(md string) string {
	if !strings.Contains(md, marker) {
		return md
	}
	out, _ := ask[string]("placeholders", map[string]any{"text": md})
	return out
}

// Redact is what other programs are given of a command's result: every picture line in any text of it becomes "[picture:
// caption]". The assistant, MCP, the local API and plugins never receive a picture's bytes (or its id); they are told it is
// there. A result with no picture in it is returned as it is.
func Redact(v any) any {
	b, err := json.Marshal(v)
	if err != nil || !bytes.Contains(b, []byte(marker)) {
		return v
	}
	var tree any
	if json.Unmarshal(b, &tree) != nil {
		return v
	}
	return redactTree(tree)
}

func redactTree(t any) any {
	switch x := t.(type) {
	case string:
		return Text(x)
	case []any:
		for i := range x {
			x[i] = redactTree(x[i])
		}
	case map[string]any:
		for k := range x {
			x[k] = redactTree(x[k])
		}
	}
	return t
}
