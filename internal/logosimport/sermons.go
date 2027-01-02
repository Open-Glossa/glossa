package logosimport

// The core reads sermons (core/src/logos/sermons.rs); writing their text is here.

import (
	"fmt"
	"strings"
)

// SermonData is a sermon to make: what a Sermon Builder document becomes in Glossa.
type SermonData struct {
	Title      string
	Passages   []string // each as OpenGlossa writes a reference
	PreachedOn string   // YYYY-MM-DD, or empty
	Theme      string
	Points     []SermonPoint
	Blocks     []SermonBlock
	Updated    int64 // UTC milliseconds
}

// SermonPoint is one heading of the outline.
type SermonPoint struct {
	Heading string
	Ref     string
	Level   int
}

// SermonBlock is a piece of the sermon's text: Markdown, or a Bible quotation whose text comes from
// a Bible installed in Glossa when the sermon is made.
type SermonBlock struct {
	Text  string       // Markdown
	Tight bool         // joins the block before it with a line break, not a blank line (list items)
	Quote *SermonQuote // when set, this block is a verse quotation
}

// SermonQuote is a verse quote in a sermon: where it is, and which Bible Logos showed it in.
type SermonQuote struct {
	Display    string // "Romans 8:28"
	OSIS       string
	Abbr       string // the Bible's short name in Logos
	Title      string
	ResourceID string
	Tag        string // the short name in the reference, such as "esv"
}

// PlainQuote is a verse quotation kept without its text: the reference, linked, and the Bible's name.
func PlainQuote(q SermonQuote) string {
	line := fmt.Sprintf("> [%s](#passage/%s)", q.Display, q.OSIS)
	if n := q.bibleName(); n != "" {
		line += " (" + strings.NewReplacer("(", "", ")", "").Replace(n) + ")"
	}
	return line
}

func (q SermonQuote) bibleName() string {
	switch {
	case q.Abbr != "":
		return q.Abbr
	case q.Title != "":
		return q.Title
	}
	return strings.ToUpper(q.Tag)
}

// Body writes the sermon's text. quote turns a verse quotation into Markdown, given the text so
// far (a Bible's licence may limit how much of it one document can quote).
func (d *SermonData) Body(quote func(q SermonQuote, sofar string) string) string {
	var b strings.Builder
	for i, bl := range d.Blocks {
		text := bl.Text
		if bl.Quote != nil {
			text = strings.TrimRight(quote(*bl.Quote, b.String()), "\n")
		}
		if text == "" {
			continue
		}
		if i > 0 && b.Len() > 0 {
			if bl.Tight {
				b.WriteString("\n")
			} else {
				b.WriteString("\n\n")
			}
		}
		b.WriteString(text)
	}
	return b.String()
}
