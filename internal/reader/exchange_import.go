package reader

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

const maxAnnotationFile = 64 << 20

type ImportParams struct {
	Path     string `json:"path,omitempty" desc:"An .annotation file"`
	Data     string `json:"data,omitempty" desc:"Or the file's text, or one annotation, or a list of annotations"`
	ItemID   string `json:"item_id,omitempty" desc:"The library book to put the highlights on. Without it, OpenGlossa uses the book it remembers or can tell by ISBN or title, and asks first when it only has a guess"`
	FileID   string `json:"file_id,omitempty" desc:"Which of the book's files; the first readable one when omitted"`
	Module   string `json:"module,omitempty" desc:"For a Bible file: the installed Bible whose words exact highlights are read in"`
	Preview  bool   `json:"preview,omitempty" desc:"Only say what would happen: nothing is added"`
	Remember bool   `json:"remember,omitempty" desc:"With item_id: remember that this file's book is that book, so the person is not asked again"`
}

// ImportAbout is what the file says about its book.
type ImportAbout struct {
	Title      string   `json:"title,omitempty"`
	Authors    []string `json:"authors,omitempty"`
	Identifier []string `json:"identifier,omitempty"`
}

type UnplacedPreview struct {
	Text   string `json:"text"`
	Reason string `json:"reason"`
}

type ImportResult struct {
	Title         string            `json:"title,omitempty" desc:"The file's own title"`
	Kind          string            `json:"kind" enum:"book,bible"`
	Count         int               `json:"count" desc:"Annotations in the file"`
	About         ImportAbout       `json:"about"`
	Book          *BookMatch        `json:"book,omitempty" desc:"The library book the highlights go on, or the one OpenGlossa suggests"`
	NeedsBook     bool              `json:"needs_book,omitempty" desc:"Nothing was added: say which book (item_id), or confirm the suggestion"`
	Module        string            `json:"module,omitempty" desc:"A Bible file: the installed Bible that matches the file, when there is one"`
	Preview       bool              `json:"preview,omitempty"`
	Added         int               `json:"added" desc:"Highlights added (with preview, that would be added)"`
	AlreadyThere  int               `json:"already_there" desc:"Highlights the book already has, which are not added again"`
	Unplaced      int               `json:"unplaced" desc:"Highlights that could not be placed: they go to the book's Couldn't place list"`
	NotHighlights int               `json:"not_highlights,omitempty" desc:"Annotations that mark no words (bookmarks)"`
	Examples      []UnplacedPreview `json:"unplaced_examples,omitempty" desc:"The first few that could not be placed"`
}

func readFileData(p ImportParams) (string, error) {
	switch {
	case p.Data != "" && p.Path != "":
		return "", command.Errorf("bad_params", "highlight.import: give path or data, not both")
	case p.Data != "":
		if len(p.Data) > maxAnnotationFile {
			return "", command.Errorf("bad_params", "highlight.import: that is too much to read at once")
		}
		return p.Data, nil
	case p.Path != "":
		fi, err := os.Stat(p.Path)
		if err != nil {
			return "", command.Errorf("not_found", "that file is not there")
		}
		if fi.Size() > maxAnnotationFile {
			return "", command.Errorf("bad_params", "that file is too big to be a highlights file")
		}
		data, err := os.ReadFile(p.Path)
		return string(data), err
	}
	return "", command.Errorf("bad_params", "highlight.import: give path or data")
}

// importFile is what the core reads from a file before planning: what it is about, and what the app has to look up.
type importFile struct {
	Title       string        `json:"title"`
	Count       int           `json:"count"`
	Kind        string        `json:"kind"`
	About       ImportAbout   `json:"about"`
	Chapters    [][2]verse.ID `json:"chapters"`    // of a Bible file without verses
	Conversions [][2]verse.ID `json:"conversions"` // Hebrew verse ranges
	PointPages  []int         `json:"point_pages"` // PDF pages whose size is needed
}

// importPlan is what an import would do. The new highlights and the unplaced ones are the core's own, handed back
// to it to write.
type importPlan struct {
	Added         int                          `json:"added"`
	AlreadyThere  int                          `json:"already_there"`
	NotHighlights int                          `json:"not_highlights"`
	Unplaced      int                          `json:"unplaced"`
	Examples      []UnplacedPreview            `json:"examples"`
	News          []map[string]json.RawMessage `json:"news"`
	Rows          []json.RawMessage            `json:"rows"`
}

func (r *ImportResult) take(p importPlan) {
	r.Added, r.AlreadyThere, r.NotHighlights, r.Unplaced, r.Examples = p.Added, p.AlreadyThere, p.NotHighlights, p.Unplaced, p.Examples
}

func (s *service) importCmd(ctx context.Context, env *command.Env, p ImportParams) (ImportResult, error) {
	if env.Store == nil {
		return ImportResult{}, command.Errorf("unavailable", "no library is open")
	}
	data, err := readFileData(p)
	if err != nil {
		return ImportResult{}, err
	}
	file, err := store.Read[importFile](ctx, env.Store, "exchange.read", map[string]any{"data": data})
	if err != nil {
		return ImportResult{}, err
	}
	res := ImportResult{Title: file.Title, Kind: file.Kind, Count: file.Count, Preview: p.Preview, About: file.About}
	if file.Count > 100000 {
		return res, command.Errorf("bad_params", "that file has too many highlights")
	}
	if file.Kind == "bible" {
		return s.importBible(ctx, env, p, data, file, res)
	}
	return s.importBook(ctx, env, p, data, file, res)
}

// writeImport puts the planned highlights, the unplaced ones and the remembered match in the library in one step.
func writeImport(ctx context.Context, env *command.Env, plan importPlan, about *ImportAbout, itemID string) error {
	if len(plan.News) == 0 && len(plan.Rows) == 0 && about == nil {
		return nil
	}
	return env.Store.WriteCommandAs(ctx, "highlight.import", "exchange.write",
		map[string]any{"news": plan.News, "rows": plan.Rows, "about": about, "item_id": itemID}, nil)
}

func (s *service) importBook(ctx context.Context, env *command.Env, p ImportParams, data string, file importFile, res ImportResult) (ImportResult, error) {
	itemID := p.ItemID
	var match BookMatch
	if itemID != "" {
		m, ok := s.bookMatch(ctx, env, itemID, "given")
		if !ok {
			return res, command.Errorf("not_found", "no item %s", itemID)
		}
		match = m
	} else {
		m, ok := s.findBook(ctx, env, file.About)
		if !ok {
			res.NeedsBook = true
			return res, nil
		}
		match, itemID = m, m.ItemID
		if m.How != "remembered" {
			res.NeedsBook = true // a guess: the person confirms it first
		}
	}
	res.Book = &match
	b, err := s.open(ctx, env, itemID, p.FileID)
	if err != nil {
		return res, err
	}
	if res.NeedsBook && !p.Preview {
		return res, nil
	}
	sizes := map[string][2]float64{}
	if b.file.Format == "pdf" {
		for _, n := range file.PointPages {
			if sec, err := pdfSection(b.file.Path, n); err == nil {
				sizes[strconv.Itoa(n)] = [2]float64{sec.Width, sec.Height}
			}
		}
	}
	plan, err := store.Read[importPlan](ctx, env.Store, "exchange.plan_book", map[string]any{"data": data, "item_id": itemID,
		"file": exchangeFile(b), "pdf_pages": pdfParagraphs(b), "page_sizes": sizes})
	if err != nil {
		return res, err
	}
	res.take(plan)
	if p.Preview {
		return res, nil
	}
	// A highlight in a Bible-type book also records the verses it falls in.
	for _, n := range plan.News {
		var a Anchor
		if json.Unmarshal(n["anchor"], &a) != nil {
			continue
		}
		if vr, ok := s.bookVerses(ctx, env, itemID, a); ok {
			n["linked"] = json.RawMessage(fmt.Sprintf("[%d,%d]", vr.Start, vr.End))
		}
	}
	var remember *ImportAbout
	if p.Remember && p.ItemID != "" {
		remember = &file.About
	}
	return res, writeImport(ctx, env, plan, remember, itemID)
}

func (s *service) importBible(ctx context.Context, env *command.Env, p ImportParams, data string, file importFile, res ImportResult) (ImportResult, error) {
	aboutID := ""
	if len(file.About.Identifier) > 0 {
		aboutID = file.About.Identifier[0]
	}
	if m, ok := s.moduleMeta(ctx, env, aboutID); ok && aboutID != "" {
		res.Module = m.ID
	}
	module := p.Module
	if module == "" {
		module = res.Module
	}
	params := map[string]any{"data": data}
	meta, haveMeta := s.moduleMeta(ctx, env, module)
	if module != "" && !haveMeta {
		return res, command.Errorf("not_found", "no Bible module %q", module)
	}
	texts := map[string]string{}
	if haveMeta {
		params["module"] = meta
		for _, c := range file.Chapters {
			s.verseTexts(ctx, env, meta.ID, c[0], c[1], texts)
		}
	}
	converted := map[string][2]verse.ID{}
	for _, c := range file.Conversions {
		if r, err := verse.ConvertRange(verse.Range{Start: c[0], End: c[1]}, verse.Hebrew, verse.English); err == nil {
			converted[strings.Join([]string{strconv.Itoa(int(c[0])), strconv.Itoa(int(c[1]))}, "-")] = [2]verse.ID{r.Start, r.End}
		}
	}
	params["texts"], params["converted"] = texts, converted
	plan, err := store.Read[importPlan](ctx, env.Store, "exchange.plan_bible", params)
	if err != nil {
		return res, err
	}
	res.take(plan)
	if p.Preview {
		return res, nil
	}
	return res, writeImport(ctx, env, plan, nil, "")
}

// Couldn't place ---------------------------------------------------------------------------------------------------

type UnplacedParams struct {
	ItemID string `json:"item_id,omitempty" desc:"The book"`
	Bible  bool   `json:"bible,omitempty" desc:"Or the Bible highlights that could not be placed"`
}

type UnplacedHighlight struct {
	ID        string `json:"id"`
	ItemID    string `json:"item_id,omitempty"`
	ItemTitle string `json:"item_title,omitempty"`
	Text      string `json:"text" desc:"The highlighted words, as the file gave them"`
	Note      string `json:"note,omitempty"`
	Reason    string `json:"reason" desc:"Why it could not be placed, in plain words"`
	CreatedAt int64  `json:"created_at"`
}

func (s *service) unplacedList(ctx context.Context, env *command.Env, p UnplacedParams) ([]UnplacedHighlight, error) {
	return read[[]UnplacedHighlight](ctx, env, "exchange.unplaced", p)
}

type UnplacedRemoveParams struct {
	ID string `json:"id" required:"true" desc:"The id of the unplaced highlight"`
}

// unplacedRemove forgets a highlight that could not be placed. It is the person's own list; the original file is
// untouched, and the removal is in the history like any other change.
func (s *service) unplacedRemove(ctx context.Context, env *command.Env, p UnplacedRemoveParams) (struct{}, error) {
	if env.Store == nil {
		return struct{}{}, command.Errorf("unavailable", "no library is open")
	}
	return struct{}{}, env.Store.WriteCommandAs(ctx, "highlight.unplaced.remove", "exchange.unplaced_remove", p, nil)
}
