//go:build !js && !goindex

package search

/*
#cgo linux,!android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_amd64
#cgo linux,!android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_arm64
#cgo android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_arm64
#cgo android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_amd64
#cgo darwin,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_amd64
#cgo darwin,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_arm64
#cgo windows,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/windows_amd64
#cgo LDFLAGS: -lglossacore
#cgo darwin LDFLAGS: -framework Security -framework CoreFoundation
#cgo linux,!android LDFLAGS: -lm -ldl -lpthread
#cgo android LDFLAGS: -lm -ldl
#cgo windows LDFLAGS: -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization -lbcrypt
#include <stdlib.h>
#include "glossacore.h"
#include "glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"path/filepath"
	"unsafe"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

// Variables so tests can change them: how many matches each slice of a broad search ranks, and the
// most items whose passages are searched range by range under a filter (core/src/index.rs).
var (
	sliceRows  = 2500
	itemRanges = 256
)

// reply unpacks and frees a reply from the Rust library.
func reply(r *C.char, out any) error {
	defer C.gc_free(r)
	var v struct {
		OK  json.RawMessage `json:"ok"`
		Err string          `json:"err"`
	}
	if err := json.Unmarshal([]byte(C.GoString(r)), &v); err != nil {
		return err
	}
	if v.Err != "" {
		return errors.New(v.Err)
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(v.OK, out)
}

type rustIndex struct{ p *C.gc_index }

func openFolderIndex(path, folderID string) (folderIndex, error) {
	cpath, cfolder := C.CString(path), C.CString(folderID)
	defer C.free(unsafe.Pointer(cpath))
	defer C.free(unsafe.Pointer(cfolder))
	var failed *C.char
	p := C.gc_open(cpath, cfolder, &failed)
	if p == nil {
		return nil, fmt.Errorf("index %s: %w", filepath.Base(path), reply(failed, nil))
	}
	return &rustIndex{p}, nil
}

// close is called once, after every run and search on the index has ended.
func (ix *rustIndex) close() error {
	C.gc_close(ix.p)
	ix.p = nil
	return nil
}

// call runs one operation. b is the book "put" writes.
func (ix *rustIndex) call(out any, req map[string]any, b *C.gc_book_t) error {
	raw, err := json.Marshal(req)
	if err != nil {
		return err
	}
	creq := C.CString(string(raw))
	defer C.free(unsafe.Pointer(creq))
	return reply(C.gc_call(ix.p, creq, b), out)
}

type rustBook struct{ p *C.gc_book_t }

func (b *rustBook) discard() {
	C.gc_free_book(b.p)
	b.p = nil
}

// rustSection is a section as the Rust library writes and reads it.
type rustSection struct {
	Loc    Locator `json:"loc"`
	Blocks []struct {
		Text    string `json:"text"`
		Heading bool   `json:"heading"`
	} `json:"blocks"`
}

// readBook extracts a file's passages. PDF text is still read in Go (pdf.go), so that its paragraphs
// do not change; the Rust library reads the other formats.
func readBook(path, format string) (b book, err error) {
	out := &rustBook{}
	if format != "pdf" {
		cpath, cformat := C.CString(path), C.CString(format)
		defer C.free(unsafe.Pointer(cpath))
		defer C.free(unsafe.Pointer(cformat))
		return out, reply(C.gc_read_book(cpath, cformat, &out.p), nil)
	}
	defer func() {
		if x := recover(); x != nil {
			b, err = out, fmt.Errorf("cannot read %s: %v", filepath.Base(path), x)
		}
	}()
	sections, err := pdfText(path)
	if err != nil {
		return out, err
	}
	send := make([]map[string]any, len(sections))
	for i, s := range sections {
		blocks := make([]map[string]any, len(s.blocks))
		for j, bl := range s.blocks {
			blocks[j] = map[string]any{"text": bl.text, "heading": bl.heading}
		}
		send[i] = map[string]any{"loc": s.loc, "blocks": blocks}
	}
	raw, err := json.Marshal(send)
	if err != nil {
		return out, err
	}
	csend := C.CString(string(raw))
	defer C.free(unsafe.Pointer(csend))
	return out, reply(C.gc_book(csend, &out.p), nil)
}

// sectionsOf reads a file's text as indexing does.
func sectionsOf(path, format string) ([]section, error) {
	if format == "pdf" {
		return pdfText(path)
	}
	cpath, cformat := C.CString(path), C.CString(format)
	defer C.free(unsafe.Pointer(cpath))
	defer C.free(unsafe.Pointer(cformat))
	var got []rustSection
	if err := reply(C.gc_sections(cpath, cformat), &got); err != nil {
		return nil, err
	}
	out := make([]section, len(got))
	for i, s := range got {
		out[i] = section{loc: s.Loc}
		for _, bl := range s.Blocks {
			out[i].blocks = append(out[i].blocks, block{text: bl.Text, heading: bl.Heading})
		}
	}
	return out, nil
}

// put replaces a file's passages and references, and discards the book.
func (ix *rustIndex) put(_ context.Context, f libFile, b book, readErr error) error {
	rb := b.(*rustBook)
	defer rb.discard()
	var msg any
	if readErr != nil {
		msg = readErr.Error()
	}
	return ix.call(nil, map[string]any{"op": "put", "file": map[string]any{"id": f.id, "item_id": f.itemID,
		"rel_path": f.rel, "sha256": f.sha, "size": f.size, "error": msg}}, rb.p)
}

func (ix *rustIndex) remove(_ context.Context, fileID string) error {
	return ix.call(nil, map[string]any{"op": "remove", "id": fileID}, nil)
}

func (ix *rustIndex) indexed(context.Context) (map[string]indexedFile, error) {
	var got map[string]struct {
		Sha  string `json:"sha"`
		Size int64  `json:"size"`
		Err  string `json:"err"`
	}
	if err := ix.call(&got, map[string]any{"op": "indexed"}, nil); err != nil {
		return nil, err
	}
	out := make(map[string]indexedFile, len(got))
	for id, f := range got {
		out[id] = indexedFile{sha: f.Sha, size: f.Size, err: f.Err}
	}
	return out, nil
}

func (ix *rustIndex) passageCount(context.Context) (n int, err error) {
	return n, ix.call(&n, map[string]any{"op": "passages"}, nil)
}

func (ix *rustIndex) getState(_ context.Context, key string) (v string) {
	if err := ix.call(&v, map[string]any{"op": "state", "key": key}, nil); err != nil {
		return ""
	}
	return v
}

func (ix *rustIndex) setState(_ context.Context, kv map[string]string) error {
	return ix.call(nil, map[string]any{"op": "set_state", "values": kv}, nil)
}

func (ix *rustIndex) fillVocab(context.Context) error {
	return ix.call(nil, map[string]any{"op": "fill_vocab"}, nil)
}

func (ix *rustIndex) checkpoint(context.Context) {
	ix.call(nil, map[string]any{"op": "checkpoint"}, nil)
}

type rustHit struct {
	PassageID int64   `json:"passage_id"`
	ItemID    string  `json:"item_id"`
	FileID    string  `json:"file_id"`
	Heading   string  `json:"heading"`
	Locator   string  `json:"locator"`
	Snippet   string  `json:"snippet"`
	Text      string  `json:"text"`
	Score     float64 `json:"score"`
	Width     int     `json:"width"`
	Start     int64   `json:"start"`
	End       int64   `json:"end"`
}

func (h rustHit) raw() rawHit {
	out := rawHit{locator: h.Locator, width: h.Width, text: h.Text}
	out.PassageID, out.ItemID, out.FileID = h.PassageID, h.ItemID, h.FileID
	out.Heading, out.Snippet, out.Score = h.Heading, h.Snippet, h.Score
	return out
}

func (ix *rustIndex) query(_ context.Context, query, mode string, exact bool, items []string, n int) ([]rawHit, error) {
	var got []rustHit
	err := ix.call(&got, map[string]any{"op": "search", "query": query, "mode": mode, "exact": exact, "items": items,
		"n": n, "slice_rows": sliceRows, "item_ranges": itemRanges}, nil)
	out := make([]rawHit, len(got))
	for i, h := range got {
		out[i] = h.raw()
	}
	return out, err
}

func (ix *rustIndex) refs(_ context.Context, r verse.Range, items []string, n int) ([]rawHit, error) {
	var got []rustHit
	err := ix.call(&got, map[string]any{"op": "refs", "start": r.Start, "end": r.End, "items": items, "n": n}, nil)
	out := make([]rawHit, len(got))
	for i, h := range got {
		out[i] = h.raw()
		cited := verse.Range{Start: verse.ID(h.Start), End: verse.ID(h.End)}
		out[i].Cites, out[i].Snippet = cited.String(), citeSnippet(h.Text, r)
	}
	return out, err
}
