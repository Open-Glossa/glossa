package bible

// Who speaks in each verse, from Glyssen's CharacterVerse.txt (speakers.tsv, made by ./speakersgen).

import (
	"context"
	_ "embed"
	"sort"
	"strconv"
	"strings"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

//go:embed speakers.tsv
var speakersTSV string

type spoken struct {
	first, last verse.ID
	certain     bool
}

type speaker struct {
	name  string
	runs  []spoken // in verse order
	books []int    // the letters written in this person's name
}

// letters are the books whose own text names who is writing, so their words are that person's wherever no
// one else is speaking.
var letters = map[string][]int{
	"Paul":          {45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57},
	"James":         {59},
	"Peter (Simon)": {60, 61},
	"Jude":          {65},
	"John":          {66},
}

type speakerData struct {
	all    []*speaker
	others []spoken // every certain run, merged: where someone is speaking
}

var speakersOnce = sync.OnceValue(func() *speakerData {
	d := &speakerData{}
	var certain []spoken
	for _, line := range strings.Split(speakersTSV, "\n") {
		name, list, ok := strings.Cut(line, "\t")
		if !ok || strings.HasPrefix(line, "#") {
			continue
		}
		s := &speaker{name: name, books: letters[name]}
		for _, f := range strings.Fields(list) {
			f, maybe := strings.CutSuffix(f, "?")
			a, b, isRun := strings.Cut(f, "-")
			if !isRun {
				b = a
			}
			first, err1 := strconv.Atoi(a)
			last, err2 := strconv.Atoi(b)
			if err1 != nil || err2 != nil {
				continue // the file is made by speakersgen and checked by the tests
			}
			r := spoken{verse.ID(first), verse.ID(last), !maybe}
			s.runs = append(s.runs, r)
			if r.certain {
				certain = append(certain, r)
			}
		}
		d.all = append(d.all, s)
	}
	sort.Slice(certain, func(i, j int) bool { return certain[i].first < certain[j].first })
	for _, r := range certain {
		if n := len(d.others); n > 0 && r.first <= d.others[n-1].last+1 {
			d.others[n-1].last = max(d.others[n-1].last, r.last)
			continue
		}
		d.others = append(d.others, r)
	}
	return d
})

// find returns the first run that ends at or after id and whether it starts at or before end.
func find(runs []spoken, id, end verse.ID) (spoken, bool) {
	i := sort.Search(len(runs), func(i int) bool { return runs[i].last >= id })
	if i < len(runs) && runs[i].first <= end {
		return runs[i], true
	}
	return spoken{}, false
}

// says reports whether the person speaks anywhere in the verses id to end (English numbering), and whether
// that is certain.
func (s *speaker) says(d *speakerData, id, end verse.ID) (ok, certain bool) {
	i := sort.Search(len(s.runs), func(i int) bool { return s.runs[i].last >= id })
	for ; i < len(s.runs) && s.runs[i].first <= end; i++ {
		ok = true
		if s.runs[i].certain {
			return true, true
		}
	}
	for _, b := range s.books {
		if id.Book() != b {
			continue
		}
		if _, other := find(d.others, id, end); !other {
			return true, true
		}
	}
	return ok, false
}

// short is a name without what tells it apart: "Peter (Simon)" is "peter", "Solomon, king" is "solomon".
func short(name string) string {
	name, _, _ = strings.Cut(name, " (")
	name, _, _ = strings.Cut(name, ", ")
	return strings.ToLower(name)
}

// lookupSpeaker finds one person by the name as listed, or by its first part when only one fits.
func lookupSpeaker(name string) (*speaker, error) {
	d := speakersOnce()
	name = strings.TrimSpace(name)
	var near, partial []*speaker
	for _, s := range d.all {
		switch {
		case strings.EqualFold(s.name, name):
			return s, nil
		case short(s.name) == strings.ToLower(name):
			near = append(near, s)
		case strings.Contains(strings.ToLower(s.name), strings.ToLower(name)):
			partial = append(partial, s)
		}
	}
	if len(near) == 0 {
		near = partial
	}
	if len(near) == 1 {
		return near[0], nil
	}
	if len(near) == 0 {
		return nil, command.Errorf("bad_params", "no one called %q speaks in the Bible; bible.speakers lists the names", name)
	}
	names := make([]string, 0, 8)
	for _, s := range near[:min(len(near), 8)] {
		names = append(names, s.name)
	}
	return nil, command.Errorf("bad_params", "which %q: %s?", name, strings.Join(names, "; "))
}

// Speaker is one person or group who speaks.
type Speaker struct {
	Name    string `json:"name"`
	Verses  int    `json:"verses" desc:"Verses where they are quoted"`
	Letters bool   `json:"letters,omitempty" desc:"Their own letters or book count as their words too"`
}

type SpeakersParams struct {
	Q   string `json:"q,omitempty" desc:"Part of a name"`
	Ref string `json:"ref,omitempty" desc:"Only those who speak in this passage, e.g. \"John 4\""`
}

func speakers(_ context.Context, _ *command.Env, p SpeakersParams) ([]Speaker, error) {
	r := verse.Range{Start: 0, End: 999_999_999}
	if p.Ref != "" {
		var err error
		if r, err = parseRef(p.Ref); err != nil {
			return nil, err
		}
	}
	d := speakersOnce()
	out := []Speaker{}
	for _, s := range d.all {
		if !strings.Contains(strings.ToLower(s.name), strings.ToLower(strings.TrimSpace(p.Q))) {
			continue
		}
		n := 0
		for _, run := range s.runs {
			n += max(0, int(min(run.last, r.End)-max(run.first, r.Start))+1)
		}
		inLetters := false
		for _, b := range s.books {
			start := verse.ID(b * 1_000_000)
			inLetters = inLetters || (r.Start <= start+999_999 && r.End >= start)
		}
		if n > 0 || inLetters {
			out = append(out, Speaker{Name: s.name, Verses: n, Letters: len(s.books) > 0})
		}
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].Verses > out[j].Verses })
	return out, nil
}

// spokenHits keeps the hits where the person speaks. Words that may be theirs rank after those that are.
func spokenHits(ctx context.Context, m *Module, who *speaker, hits []Hit) []Hit {
	d := speakersOnce()
	kept, maybe := hits[:0:0], []Hit{}
	for _, h := range hits {
		id := m.FromModule(ctx, h.ID, verse.English)
		end := id
		if h.End != 0 {
			end = m.FromModule(ctx, h.End, verse.English)
		}
		ok, certain := who.says(d, id, end)
		if !ok {
			continue
		}
		if h.Maybe = !certain; certain {
			kept = append(kept, h)
		} else {
			maybe = append(maybe, h)
		}
	}
	return append(kept, maybe...)
}
