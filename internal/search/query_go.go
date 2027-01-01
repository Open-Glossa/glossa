//go:build js || goindex

package search

import (
	"context"
	"database/sql"
	"errors"
	"sort"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/fuzzy"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// query searches one index, forgiving other word forms unless exact is set.
func (ix *index) query(ctx context.Context, query, mode string, exact bool, items []string, n int) ([]rawHit, error) {
	m := fuzzy.Exact(query, mode)
	if !exact {
		var err error
		if m, err = ix.match(ctx, query, mode); err != nil {
			return nil, err
		}
	}
	return ix.search(ctx, m, items, n)
}

// Ranking cost grows with the number of matching passages, since FTS5 scores every match before
// it can sort. So each index is searched in slices of its passage IDs, and each slice stops after
// sliceRows matches. A search with fewer matches than that in every slice is ranked exactly; a
// broader one (a very common word) is ranked among the first sliceRows matches of every slice,
// which spreads the hits across the whole library and keeps the search under a second.
const slices = 8

// Variables so tests can change them.
var (
	sliceRows  = 2500
	itemRanges = 256 // the most items whose passages are searched range by range under a filter
)

// idRange is a span of passage IDs.
type idRange struct{ lo, hi int64 }

const itemFilter = ` AND p.file IN (SELECT num FROM indexed WHERE item_id IN (SELECT value FROM json_each(?)))`

// search ranks the passages matching an FTS5 query and returns the best n with snippets. Ranking
// happens first, on the full-text index alone, so snippets are built only for the passages kept.
func (ix *index) search(ctx context.Context, match string, items []string, n int) ([]rawHit, error) {
	ranges, filtered, err := ix.ranges(ctx, items)
	if err != nil || len(ranges) == 0 {
		return nil, err
	}
	q := `SELECT rowid, bm25(passages_fts, 2.0, 1.0) FROM passages_fts
		WHERE passages_fts MATCH ? AND rowid BETWEEN ? AND ? LIMIT ?`
	if filtered {
		q = `SELECT passages_fts.rowid, bm25(passages_fts, 2.0, 1.0) FROM passages_fts
			JOIN passages p ON p.id = passages_fts.rowid
			WHERE passages_fts MATCH ? AND passages_fts.rowid BETWEEN ? AND ?` + itemFilter + ` LIMIT ?`
	}
	per := max(n, slices*sliceRows/len(ranges))
	// Each statement pays FTS5's set-up for bm25 (counting the passages that match each phrase), so
	// the ranges are searched on several read connections at once.
	var (
		all      []ranked
		mu       sync.Mutex
		wg       sync.WaitGroup
		firstErr error
		next     = make(chan idRange)
	)
	for range min(readConns, len(ranges)) {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for r := range next {
				args := []any{match, r.lo, r.hi}
				if filtered {
					args = append(args, jsonList(items))
				}
				found, err := ix.rank(ctx, q, append(args, per)...)
				mu.Lock()
				all = append(all, found...)
				if err != nil && firstErr == nil {
					firstErr = err
				}
				mu.Unlock()
			}
		}()
	}
	for _, r := range ranges {
		next <- r
	}
	close(next)
	wg.Wait()
	if firstErr != nil {
		return nil, firstErr
	}
	sort.Slice(all, func(i, j int) bool {
		if all[i].rank != all[j].rank {
			return all[i].rank < all[j].rank
		}
		return all[i].id < all[j].id
	})
	all = all[:min(n, len(all))]
	snip, err := ix.rd.PrepareContext(ctx, `SELECT i.item_id, i.file_id, p.heading, p.body_z,
		snippet(passages_fts, 1, '<mark>', '</mark>', '…', 24)
		FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid JOIN indexed i ON i.num = p.file
		WHERE passages_fts MATCH ? AND passages_fts.rowid = ?`)
	if err != nil {
		return nil, err
	}
	defer snip.Close()
	out := make([]rawHit, 0, len(all))
	for _, a := range all {
		h := rawHit{}
		h.PassageID, h.Score = a.id, -a.rank
		var z []byte
		err := snip.QueryRowContext(ctx, match, a.id).Scan(&h.ItemID, &h.FileID, &h.Heading, &z, &h.Snippet)
		if errors.Is(err, sql.ErrNoRows) {
			continue // the book was re-indexed meanwhile
		}
		if err == nil {
			h.locator, _, err = unpackPassage(z)
		}
		if err != nil {
			return nil, err
		}
		out = append(out, h)
	}
	return out, nil
}

type ranked struct {
	id   int64
	rank float64
}

func (ix *index) rank(ctx context.Context, q string, args ...any) ([]ranked, error) {
	rows, err := ix.rd.QueryContext(ctx, q, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []ranked
	for rows.Next() {
		var h ranked
		if err := rows.Scan(&h.id, &h.rank); err != nil {
			return nil, err
		}
		out = append(out, h)
	}
	return out, rows.Err()
}

// ranges returns the passage ID ranges to search: slices of the whole index, or, under an item
// filter, the items' own ranges when there are few of them. filtered says the ranges still need
// the item filter.
func (ix *index) ranges(ctx context.Context, items []string) (rs []idRange, filtered bool, err error) {
	if items != nil {
		rows, err := ix.rd.QueryContext(ctx, `SELECT first_id, first_id + passages - 1 FROM indexed
			WHERE passages > 0 AND item_id IN (SELECT value FROM json_each(?)) ORDER BY first_id LIMIT ?`,
			jsonList(items), itemRanges+1)
		if err != nil {
			return nil, false, err
		}
		defer rows.Close()
		for rows.Next() {
			var r idRange
			if err := rows.Scan(&r.lo, &r.hi); err != nil {
				return nil, false, err
			}
			rs = append(rs, r)
		}
		if err := rows.Err(); err != nil || len(rs) <= itemRanges {
			return rs, false, err
		}
	}
	var top int64
	if err := ix.rd.QueryRowContext(ctx, `SELECT COALESCE(MAX(id), 0) FROM passages`).Scan(&top); err != nil {
		return nil, false, err
	}
	if top == 0 {
		return nil, false, nil
	}
	rs = rs[:0]
	step := (top + slices - 1) / slices
	for lo := int64(1); lo <= top; lo += step {
		rs = append(rs, idRange{lo, min(lo+step-1, top)})
	}
	return rs, items != nil, nil
}

// refs finds passages citing a range that overlaps r. Citations never cross books, so the scan
// starts at r's book.
func (ix *index) refs(ctx context.Context, r verse.Range, items []string, n int) ([]rawHit, error) {
	top := `SELECT x.passage_id, MIN(x.verse_end - x.verse_start) AS width, x.verse_start, x.verse_end
		FROM refs x WHERE x.verse_start BETWEEN ? AND ? AND x.verse_end >= ?`
	args := []any{int64(r.Start.Book()) * 1_000_000, int64(r.End), int64(r.Start)}
	if items != nil {
		top += ` AND x.passage_id IN (SELECT id FROM passages p WHERE 1` + itemFilter + `)`
		args = append(args, jsonList(items))
	}
	top += ` GROUP BY x.passage_id ORDER BY width, x.passage_id LIMIT ?`
	rows, err := ix.rd.QueryContext(ctx, `SELECT p.id, i.item_id, i.file_id, p.heading, p.body_z,
		t.width, t.verse_start, t.verse_end FROM (`+top+`) t JOIN passages p ON p.id = t.passage_id
		JOIN indexed i ON i.num = p.file ORDER BY t.width, p.id`, append(args, n)...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []rawHit
	for rows.Next() {
		var h rawHit
		var start, end int64
		var z []byte
		if err := rows.Scan(&h.PassageID, &h.ItemID, &h.FileID, &h.Heading, &z, &h.width,
			&start, &end); err != nil {
			return nil, err
		}
		if h.locator, h.text, err = unpackPassage(z); err != nil {
			return nil, err
		}
		cited := verse.Range{Start: verse.ID(start), End: verse.ID(end)}
		h.Cites = cited.String()
		h.Snippet = citeSnippet(h.text, r)
		out = append(out, h)
	}
	return out, rows.Err()
}
