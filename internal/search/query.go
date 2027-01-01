package search

import (
	"context"
	"database/sql"
	"encoding/json"
	"sort"
	"strings"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/fuzzy"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// maxPerFolder caps the hits taken from one folder's index before merging; paging stops there.
const maxPerFolder = 1000

// Filter narrows a search to some books.
type Filter struct {
	ItemIDs      []string `json:"item_ids,omitempty" desc:"Only these items"`
	Kind         string   `json:"kind,omitempty" desc:"Only items of this kind, e.g. book, commentary"`
	Author       string   `json:"author,omitempty" desc:"Only items crediting a person whose name contains this text"`
	FolderIDs    []string `json:"folder_ids,omitempty" desc:"Only books in these library folders"`
	CollectionID string   `json:"collection_id,omitempty" desc:"Only books in this collection: one of yours, or a built-in grouping from collection.list"`
}

// Hit is one matching passage.
type Hit struct {
	PassageID int64    `json:"passage_id"`
	ItemID    string   `json:"item_id"`
	Title     string   `json:"title"`
	Kind      string   `json:"kind"`
	Authors   []string `json:"authors"`
	FileID    string   `json:"file_id"`
	RelPath   string   `json:"rel_path" desc:"The file's path within its library folder"`
	Format    string   `json:"format"`
	FolderID  string   `json:"folder_id"`
	Online    bool     `json:"online" desc:"False when the book's folder is on a drive that is not mounted"`
	Heading   string   `json:"heading,omitempty" desc:"The nearest heading before the passage"`
	Locator   Locator  `json:"locator" desc:"Where the passage starts in the file"`
	Snippet   string   `json:"snippet" desc:"Text around the match, with matches wrapped in <mark></mark>"`
	Score     float64  `json:"score,omitempty" desc:"search.query: higher is better"`
	Cites     string   `json:"cites,omitempty" desc:"search.refs: the reference the passage cites"`
}

type QueryParams struct {
	Query string `json:"query" required:"true" desc:"Words to find"`
	Mode  string `json:"mode,omitempty" enum:"all,any,phrase,fts" desc:"all words (default), any word, the exact phrase, or raw FTS5 syntax"`
	Exact bool   `json:"exact,omitempty" desc:"Match only the words as typed; by default other forms of a word and near spellings match too"`
	Filter
	Limit  int `json:"limit,omitempty" desc:"Most hits to return (default 20, at most 200)"`
	Offset int `json:"offset,omitempty" desc:"Hits to skip, for paging"`
}

type QueryResult struct {
	Hits       []Hit    `json:"hits"`
	More       bool     `json:"more" desc:"More hits follow this page"`
	Incomplete []string `json:"incomplete" desc:"Folders not indexed yet or being indexed, so their books may be missing"`
}

// rawHit is a hit as read from one index.
type rawHit struct {
	Hit
	locator string
	width   int // search.refs: verses in the cited range
	text    string
}

func (s *service) queryCmd(ctx context.Context, env *command.Env, p QueryParams) (QueryResult, error) {
	match := fuzzy.Exact(p.Query, p.Mode)
	if strings.Trim(match, `" `) == "" {
		return QueryResult{}, command.Errorf("bad_params", "search.query: query has no words")
	}
	return s.merged(ctx, env, p.Filter, p.Limit, p.Offset, func(ix folderIndex, items []string, n int) ([]rawHit, error) {
		return ix.query(ctx, p.Query, p.Mode, p.Exact, items, n)
	}, func(a, b rawHit) bool { return a.Score > b.Score })
}

type RefsParams struct {
	Ref string `json:"ref" required:"true" desc:"A Bible reference, e.g. \"Rom 8:28\" or \"John 3\""`
	Filter
	Limit  int `json:"limit,omitempty" desc:"Most hits to return (default 20, at most 200)"`
	Offset int `json:"offset,omitempty" desc:"Hits to skip, for paging"`
}

// refsCmd returns passages whose citations overlap the reference, closest citations first.
func (s *service) refsCmd(ctx context.Context, env *command.Env, p RefsParams) (QueryResult, error) {
	r, err := verse.Parse(p.Ref)
	if err != nil {
		return QueryResult{}, command.Errorf("bad_params", "search.refs: %v", err)
	}
	res, err := s.merged(ctx, env, p.Filter, p.Limit, p.Offset, func(ix folderIndex, items []string, n int) ([]rawHit, error) {
		return ix.refs(ctx, r, items, n)
	}, func(a, b rawHit) bool {
		if a.width != b.width {
			return a.width < b.width
		}
		if a.PassageID != b.PassageID {
			return a.PassageID < b.PassageID
		}
		return a.FolderID < b.FolderID
	})
	return res, err
}

type searchFn func(ix folderIndex, items []string, limit int) ([]rawHit, error)

// merged runs fn on every folder's index at once, merges the hits in order and returns one page.
func (s *service) merged(ctx context.Context, env *command.Env, f Filter, limit, offset int, fn searchFn,
	less func(a, b rawHit) bool) (QueryResult, error) {
	if limit <= 0 {
		limit = 20
	}
	limit, offset = min(limit, 200), max(offset, 0)
	if offset+limit > maxPerFolder {
		return QueryResult{}, command.Errorf("bad_params", "cannot page past %d hits; narrow the search", maxPerFolder)
	}
	res := QueryResult{Hits: []Hit{}, Incomplete: []string{}}
	all, err := s.folders(ctx, env)
	if err != nil {
		return res, err
	}
	folders, err := pick(all, f.FolderIDs...)
	if err != nil {
		return res, err
	}
	items, err := filterItems(ctx, env.Store, f)
	if err != nil || (items != nil && len(items) == 0) {
		return res, err
	}
	hits, incomplete, err := s.fanOut(folders, items, offset+limit+1, fn)
	if err != nil {
		return res, err
	}
	res.Incomplete = incomplete
	sort.SliceStable(hits, func(i, j int) bool { return less(hits[i], hits[j]) })
	if res.More = len(hits) > offset+limit; res.More {
		hits = hits[:offset+limit]
	}
	if offset >= len(hits) {
		return res, nil
	}
	res.Hits, err = enrich(ctx, env.Store, hits[offset:])
	return res, err
}

// fanOut queries each folder's index concurrently.
func (s *service) fanOut(folders []library.Folder, items []string, n int, fn searchFn) ([]rawHit, []string, error) {
	var mu sync.Mutex
	var wg sync.WaitGroup
	var hits []rawHit
	incomplete := []string{}
	var firstErr error
	for _, f := range folders {
		wg.Add(1)
		go func() {
			defer wg.Done()
			ix, err := s.index(f.ID, false)
			var found []rawHit
			if err == nil && ix != nil {
				found, err = fn(ix, items, n)
			}
			mu.Lock()
			defer mu.Unlock()
			if err != nil && firstErr == nil {
				firstErr = err
			}
			if ix == nil || s.running(f.ID) {
				incomplete = append(incomplete, f.ID)
			}
			for _, h := range found {
				h.FolderID, h.Online = f.ID, f.Online
				hits = append(hits, h)
			}
		}()
	}
	wg.Wait()
	sort.Strings(incomplete)
	if firstErr != nil && (strings.Contains(firstErr.Error(), "fts5") || strings.Contains(firstErr.Error(), "no such column")) {
		return nil, nil, command.Errorf("bad_params", "bad search syntax: %v", firstErr)
	}
	return hits, incomplete, firstErr
}

func (s *service) running(folderID string) bool {
	s.mu.Lock()
	j := s.jobs[folderID]
	s.mu.Unlock()
	return j != nil && j.progress().Running
}

// citeSnippet returns the text around the first citation overlapping r, with it marked.
func citeSnippet(text string, r verse.Range) string {
	for _, c := range findRefs(text) {
		if !c.r.Overlaps(r) {
			continue
		}
		from, to := max(c.start-120, 0), min(c.end+120, len(text))
		for from > 0 && !isRuneStart(text[from]) {
			from--
		}
		for to < len(text) && !isRuneStart(text[to]) {
			to++
		}
		s := text[from:c.start] + "<mark>" + text[c.start:c.end] + "</mark>" + text[c.end:to]
		if from > 0 {
			s = "…" + s
		}
		if to < len(text) {
			s += "…"
		}
		return s
	}
	return text
}

func isRuneStart(b byte) bool { return b&0xC0 != 0x80 }

func jsonList(ids []string) string {
	b, _ := json.Marshal(ids)
	return string(b)
}

// filterItems returns the IDs of the items a filter allows, or nil when it allows every item.
func filterItems(ctx context.Context, st *store.Store, f Filter) ([]string, error) {
	if len(f.ItemIDs) == 0 && f.Kind == "" && f.Author == "" && f.CollectionID == "" {
		return nil, nil
	}
	q := `SELECT i.id FROM items i WHERE i.deleted_at IS NULL`
	var args []any
	if len(f.ItemIDs) > 0 {
		q += ` AND i.id IN (SELECT value FROM json_each(?))`
		args = append(args, jsonList(f.ItemIDs))
	}
	if f.Kind != "" {
		q += ` AND i.kind = ?`
		args = append(args, f.Kind)
	}
	if f.Author != "" {
		q += ` AND EXISTS (SELECT 1 FROM item_people ip JOIN people pe ON pe.id = ip.person_id
			WHERE ip.item_id = i.id AND pe.name LIKE ? ESCAPE '\')`
		args = append(args, likeArg(f.Author))
	}
	if f.CollectionID != "" {
		in, err := library.CollectionItemIDs(ctx, st, f.CollectionID)
		if err != nil {
			return nil, err
		}
		q += ` AND i.id IN (SELECT value FROM json_each(?))`
		args = append(args, jsonList(in))
	}
	out := []string{}
	rows, err := st.Query(ctx, q, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		out = append(out, id)
	}
	return out, rows.Err()
}

func likeArg(s string) string {
	r := strings.NewReplacer(`\`, `\\`, `%`, `\%`, `_`, `\_`)
	return "%" + r.Replace(s) + "%"
}

// enrich adds catalogue details from library.db. Hits on items that have left the library are
// dropped; the index forgets them on its next run.
func enrich(ctx context.Context, st *store.Store, raw []rawHit) ([]Hit, error) {
	itemIDs, fileIDs := []string{}, []string{}
	for _, h := range raw {
		itemIDs, fileIDs = append(itemIDs, h.ItemID), append(fileIDs, h.FileID)
	}
	items := map[string][2]string{}
	err := each(ctx, st, `SELECT id, title, kind FROM items WHERE deleted_at IS NULL
		AND id IN (SELECT value FROM json_each(?))`, itemIDs, func(r *sql.Rows) error {
		var id, title, kind string
		err := r.Scan(&id, &title, &kind)
		items[id] = [2]string{title, kind}
		return err
	})
	if err != nil {
		return nil, err
	}
	authors := map[string][]string{}
	err = each(ctx, st, `SELECT ip.item_id, pe.name FROM item_people ip JOIN people pe ON pe.id = ip.person_id
		WHERE ip.role = 'author' AND ip.item_id IN (SELECT value FROM json_each(?)) ORDER BY ip.position`,
		itemIDs, func(r *sql.Rows) error {
			var id, name string
			err := r.Scan(&id, &name)
			authors[id] = append(authors[id], name)
			return err
		})
	if err != nil {
		return nil, err
	}
	files := map[string][2]string{}
	err = each(ctx, st, `SELECT id, rel_path, format FROM files WHERE id IN (SELECT value FROM json_each(?))`,
		fileIDs, func(r *sql.Rows) error {
			var id, rel, format string
			err := r.Scan(&id, &rel, &format)
			files[id] = [2]string{rel, format}
			return err
		})
	if err != nil {
		return nil, err
	}
	out := []Hit{}
	for _, h := range raw {
		it, ok := items[h.ItemID]
		if !ok {
			continue
		}
		hit := h.Hit
		hit.Title, hit.Kind, hit.Authors = it[0], it[1], authors[h.ItemID]
		if hit.Authors == nil {
			hit.Authors = []string{}
		}
		hit.RelPath, hit.Format = files[h.FileID][0], files[h.FileID][1]
		json.Unmarshal([]byte(h.locator), &hit.Locator)
		out = append(out, hit)
	}
	return out, nil
}

func each(ctx context.Context, st *store.Store, q string, ids []string, fn func(*sql.Rows) error) error {
	rows, err := st.Query(ctx, q, jsonList(ids))
	if err != nil {
		return err
	}
	defer rows.Close()
	for rows.Next() {
		if err := fn(rows); err != nil {
			return err
		}
	}
	return rows.Err()
}
