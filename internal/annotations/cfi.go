package annotations

import (
	"errors"
	"fmt"
	"strconv"
	"strings"
)

// An EPUB CFI names a place by the steps down the document's elements: an even step is the Nth element child
// (counting from 1, so /4 is the second element), an odd step is the text between elements, and ":N" is the
// character offset in UTF-16 units. A range is written "P,S,E": the path both ends share, then the rest of the
// start and of the end. The format's EPUBCFISelector holds the part inside the chapter, so "/4/10,/2/1:1,/3:4".

// Step is one step of a path.
type Step struct {
	N  int
	ID string // an optional [assertion]; not needed to follow the path
}

// Point is a place: the steps from the chapter's root, and the character offset in the text it ends at.
type Point struct {
	Steps  []Step
	Offset int
}

// CFIRange is the text between two points.
type CFIRange struct {
	Spine int // the chapter's place in the reading order (1-based) when the CFI names it, else 0
	Start Point
	End   Point
}

// ParseCFI reads the value of an EPUBCFISelector, or of the older FragmentSelector ("epubcfi(/6/4!/4,/2/1:1,/3:4)").
func ParseCFI(value string) (CFIRange, error) {
	v := strings.TrimSpace(value)
	var r CFIRange
	if rest, ok := strings.CutPrefix(v, "epubcfi("); ok {
		v = strings.TrimSuffix(rest, ")")
	}
	if i := strings.LastIndex(v, "!"); i >= 0 {
		spine, err := parseSteps(strings.TrimSuffix(v[:i], ","))
		if err != nil {
			return r, err
		}
		if n := len(spine.Steps); n >= 2 && spine.Steps[0].N == 6 && spine.Steps[n-1].N%2 == 0 {
			r.Spine = spine.Steps[n-1].N / 2
		}
		v = v[i+1:]
	}
	parts := splitTop(v)
	switch len(parts) {
	case 1:
		p, err := parseSteps(parts[0])
		if err != nil {
			return r, err
		}
		r.Start, r.End = p, p
	case 3:
		parent, err := parseSteps(parts[0])
		if err != nil {
			return r, err
		}
		for i, rest := range parts[1:] {
			p, err := parseSteps(rest)
			if err != nil {
				return r, err
			}
			pt := Point{Steps: append(append([]Step{}, parent.Steps...), p.Steps...), Offset: p.Offset}
			if len(p.Steps) == 0 && parent.Offset > 0 && p.Offset == 0 {
				pt.Offset = parent.Offset
			}
			if i == 0 {
				r.Start = pt
			} else {
				r.End = pt
			}
		}
	default:
		return r, errors.New("a CFI is a path or a range of three parts")
	}
	if len(r.Start.Steps) == 0 || len(r.End.Steps) == 0 {
		return r, errors.New("the CFI has no steps")
	}
	return r, nil
}

// splitTop splits on commas that are not inside [...] and not escaped with ^.
func splitTop(s string) []string {
	var out []string
	depth, from := 0, 0
	for i := 0; i < len(s); i++ {
		switch s[i] {
		case '^':
			i++
		case '[':
			depth++
		case ']':
			if depth > 0 {
				depth--
			}
		case ',':
			if depth == 0 {
				out = append(out, s[from:i])
				from = i + 1
			}
		}
	}
	return append(out, s[from:])
}

func parseSteps(s string) (Point, error) {
	var p Point
	i := 0
	for i < len(s) {
		switch s[i] {
		case '/':
			j := i + 1
			for j < len(s) && s[j] >= '0' && s[j] <= '9' {
				j++
			}
			n, err := strconv.Atoi(s[i+1 : j])
			if err != nil || n < 1 {
				return p, fmt.Errorf("bad step in the CFI at %q", s[i:])
			}
			st := Step{N: n}
			if j < len(s) && s[j] == '[' {
				end, id := assertion(s, j)
				st.ID, j = id, end
			}
			p.Steps = append(p.Steps, st)
			i = j
		case ':':
			j := i + 1
			for j < len(s) && s[j] >= '0' && s[j] <= '9' {
				j++
			}
			n, err := strconv.Atoi(s[i+1 : j])
			if err != nil {
				return p, fmt.Errorf("bad offset in the CFI at %q", s[i:])
			}
			p.Offset = n
			i = j
			if i < len(s) && s[i] == '[' { // a text assertion after the offset
				i, _ = assertion(s, i)
			}
		default:
			return p, fmt.Errorf("the CFI has %q where a step belongs", s[i:])
		}
	}
	return p, nil
}

// assertion reads "[...]" starting at s[at] and returns where it ends and what it holds.
func assertion(s string, at int) (end int, text string) {
	var b strings.Builder
	for i := at + 1; i < len(s); i++ {
		switch s[i] {
		case '^':
			i++
			if i < len(s) {
				b.WriteByte(s[i])
			}
		case ']':
			return i + 1, b.String()
		default:
			b.WriteByte(s[i])
		}
	}
	return len(s), b.String()
}
