package reader

import (
	"context"
	"os"
	"path/filepath"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/search"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Highlights go out and come in as Readium Annotations (ADR 0018). The Rust core makes, reads and places them
// (core/src/commands/exchange.rs); the app hands it what only Go reads yet: the library item, a PDF's text and a
// Bible's verses.

const annotationExtension = ".annotation"

type ExportParams struct {
	ItemID string `json:"item_id,omitempty" desc:"The library book whose highlights to export"`
	FileID string `json:"file_id,omitempty" desc:"Which of the book's files; the first readable one when omitted"`
	Module string `json:"module,omitempty" desc:"Or a Bible (bible.modules): its highlights on verses"`
	Path   string `json:"path,omitempty" desc:"Where to write the .annotation file; without it the file's text comes back in data"`
}

type ExportResult struct {
	Count         int    `json:"count" desc:"Highlights in the file"`
	Title         string `json:"title" desc:"The book or Bible the file is for"`
	Path          string `json:"path,omitempty" desc:"The file written"`
	FileName      string `json:"file_name" desc:"A name for the file, ending .annotation"`
	Data          string `json:"data,omitempty" desc:"The file's text, when no path was given"`
	QuotesLeftOut bool   `json:"quotes_left_out,omitempty" desc:"The book's or Bible's licence does not allow this much of its text in a file, so the file holds places only"`
}

// versionString names the app in the file's generator.
var versionString = func() string { return core.Version }

func (s *service) exportCmd(ctx context.Context, env *command.Env, p ExportParams) (ExportResult, error) {
	if env.Store == nil {
		return ExportResult{}, command.Errorf("unavailable", "no library is open")
	}
	if (p.ItemID == "") == (p.Module == "") {
		return ExportResult{}, command.Errorf("bad_params", "highlight.export: give item_id (a book) or module (a Bible)")
	}
	var res ExportResult
	var err error
	if p.ItemID != "" {
		res, err = s.exportBook(ctx, env, p)
	} else {
		res, err = s.exportBible(ctx, env, p.Module)
	}
	if err != nil || p.Path == "" {
		return res, err
	}
	path := p.Path
	if !strings.EqualFold(filepath.Ext(path), annotationExtension) {
		path += annotationExtension
	}
	if err := os.WriteFile(path, []byte(res.Data), 0o644); err != nil {
		return ExportResult{}, command.Errorf("failed", "the file could not be written: %v", err)
	}
	res.Path, res.Data = path, ""
	return res, nil
}

// exchangeFile is a book's file as the core reads it.
func exchangeFile(b book) map[string]any {
	return map[string]any{"path": b.file.Path, "format": b.file.Format, "rel_path": b.file.RelPath}
}

// pdfParagraphs reads the text of every PDF page as paragraphs of its text blocks; empty for other books, and when
// the file cannot be read.
func pdfParagraphs(b book) map[int][]string {
	pages := map[int][]string{}
	if b.file.Format != "pdf" {
		return pages
	}
	secs, err := search.ReadSections(b.file.Path, "pdf")
	if err != nil {
		return pages
	}
	for i, sec := range secs {
		paras := []string{}
		for _, bl := range sec.Blocks {
			paras = append(paras, bl.Text)
		}
		pages[sectionNumber(sec.Loc, i)] = paras
	}
	return pages
}

func (s *service) exportBook(ctx context.Context, env *command.Env, p ExportParams) (ExportResult, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return ExportResult{}, err
	}
	lic := effectiveLicence(b.item)
	total := 0
	if lic.Export != nil && lic.Export.Percent > 0 {
		if total, err = s.bookPages(b); err != nil {
			return ExportResult{}, err
		}
	}
	return store.Read[ExportResult](ctx, env.Store, "exchange.export_book", map[string]any{"item": b.item,
		"file": exchangeFile(b), "licence": lic, "total_pages": total, "pdf_pages": pdfParagraphs(b), "version": versionString()})
}
