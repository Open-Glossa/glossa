package reader

import (
	"context"
	"strings"
	"unicode/utf8"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/search"
)

// Licence limits are in pages. Copied text is measured in page equivalents of charsPerPage
// characters; a book's length is its PDF page count, or its text length in page equivalents.
const charsPerPage = 2000

// effectiveLicence is the licence the user decided, or, while undecided, the cautious default for
// an unknown licence with any credit the metadata suggests.
func effectiveLicence(it library.Item) licence.Licence {
	if it.Licence != nil {
		return *it.Licence
	}
	l, _ := licence.Defaults(licence.Unknown, "")
	if it.Suggested != nil {
		l.RightsHolder, l.Attribution = it.Suggested.RightsHolder, it.Suggested.Attribution
	}
	return l
}

type CopyParams struct {
	BookParams
	Text    string `json:"text" required:"true" desc:"The selected text to copy"`
	Credit  bool   `json:"credit,omitempty" desc:"Name the book's author and title under the text even when the licence asks for no credit"`
	Preview bool   `json:"preview,omitempty" desc:"Only check the licence: nothing is counted towards the daily limit and no text is returned"`
}

type CopyResult struct {
	Allowed     bool   `json:"allowed"`
	Text        string `json:"text,omitempty" desc:"What to put on the clipboard: the text and the attribution line"`
	Attribution string `json:"attribution,omitempty"`
	Reason      string `json:"reason,omitempty" desc:"Why the copy was refused"`
	Chars       int    `json:"chars" desc:"Characters in this copy"`
	CopiedToday int    `json:"copied_today" desc:"Characters copied from this book today, including this copy if allowed"`
	DailyLimit  int    `json:"daily_limit,omitempty" desc:"Characters the licence allows per day; absent when unlimited"`
	Confirm     bool   `json:"confirm,omitempty" desc:"The licence was never confirmed by the user"`
}

func (s *service) copyCmd(ctx context.Context, env *command.Env, p CopyParams) (CopyResult, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return CopyResult{}, err
	}
	lic := effectiveLicence(b.item)
	total := 0
	if lic.Export != nil && lic.Export.Percent > 0 {
		if total, err = s.bookPages(b); err != nil {
			return CopyResult{}, err
		}
	}
	params := map[string]any{"item_id": b.item.ID, "text": p.Text, "day": s.today(), "preview": p.Preview,
		"total_pages": total, "licence": lic}
	if p.Credit {
		params["credit"] = creditLine(b.item)
	}
	var out CopyResult
	err = env.Store.WriteCommandAs(ctx, "book.copy", "reading.copy", params, &out)
	return out, err
}

// creditLine names a book by its authors and title.
func creditLine(it library.Item) string {
	var names []string
	for _, p := range it.People {
		if p.Role == "author" {
			names = append(names, p.Name)
		}
	}
	if len(names) == 0 {
		return it.Title
	}
	return strings.Join(names, ", ") + ", " + it.Title
}

// pages is the number of page equivalents n characters take.
func pages(n int) int { return (n + charsPerPage - 1) / charsPerPage }

// bookPages is the book's length for percentage limits, cached per file version.
func (s *service) bookPages(b book) (int, error) {
	if b.file.Format == "pdf" {
		return pdfPages(b.file.Path)
	}
	key := b.file.ID + "@" + b.file.SHA256
	s.mu.Lock()
	n, ok := s.length[key]
	s.mu.Unlock()
	if !ok {
		secs, err := search.ReadSections(b.file.Path, b.file.Format)
		if err != nil {
			return 0, unreadable(err)
		}
		for _, sec := range secs {
			for _, bl := range sec.Blocks {
				n += utf8.RuneCountInString(bl.Text)
			}
		}
		s.mu.Lock()
		if len(s.length) > 256 {
			clear(s.length)
		}
		s.length[key] = n
		s.mu.Unlock()
	}
	return max(pages(n), 1), nil
}
