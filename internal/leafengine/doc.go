package leafengine

import (
	"encoding/json"
	"strings"
)

// Document is what OpenGlossa uses of the engine's answer. The names are the module's (its leaf.Document); they are
// declared here because importing that package would put a second copy of the engine into the program.
type Document struct {
	Header struct {
		Title *string `json:"title"`
		By    *string `json:"by"`
	} `json:"header"`
	Artifacts   []Artifact        `json:"artifacts"`
	Chains      []json.RawMessage `json:"chains"`
	Rules       []json.RawMessage `json:"rules"`
	Diagnostics []Diagnostic      `json:"diagnostics"`
}

// Artifact is one highlight, note, cross-reference or reading log entry.
type Artifact struct {
	Kind          string `json:"kind"`
	ID            string `json:"id"`
	Ref           string `json:"ref"`
	From          string `json:"from"`
	To            string `json:"to"`
	Bidirectional bool   `json:"bidirectional"`
	Text          string `json:"text"`
	Line          int    `json:"line"`
	Blame         struct {
		By         string  `json:"by"`
		Via        *string `json:"via"`
		Status     string  `json:"status"`
		VerifiedBy *string `json:"verifiedBy"`
	} `json:"blame"`
}

// Proposed reports whether AI or a tool made this and no person has checked it, as the module's IsProposed does.
func (a Artifact) Proposed() bool {
	return a.Blame.Status == "proposed" || (strings.HasPrefix(a.Blame.By, "ai:") && a.Blame.VerifiedBy == nil)
}

// FromChain reports whether this is a cross-reference the engine made from a chain, not one written in the file.
func (a Artifact) FromChain() bool { return a.Kind == "xref" && strings.HasPrefix(a.ID, "chain:") }

// Diagnostic is something the engine found wrong with a line.
type Diagnostic struct {
	Line     int    `json:"line"`
	Severity string `json:"severity"`
	Code     string `json:"code"`
}
