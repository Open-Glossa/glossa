package library

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/store"
)

type Facet struct {
	Facet      string  `json:"facet" required:"true" desc:"e.g. subject, type, tradition"`
	Value      string  `json:"value" required:"true" desc:"The facet's value, such as a type or a tradition"`
	Origin     string  `json:"origin,omitempty" enum:"metadata,bisac,user" desc:"Who set it: user, rule or suggested"`
	Reason     string  `json:"reason,omitempty" desc:"For a value set automatically, why, in plain words"`
	Confidence float64 `json:"confidence,omitempty" desc:"For a value set automatically, how sure the guess is, 0 to 1"`
}

type ItemsParams struct {
	Kind         string `json:"kind,omitempty" desc:"Only items of this kind, e.g. book, bible, commentary"`
	FolderID     string `json:"folder_id,omitempty" desc:"Only items with a file in this library folder"`
	Author       string `json:"author,omitempty" desc:"Text in a credited person's name"`
	Text         string `json:"text,omitempty" desc:"Text in the title or subtitle"`
	Facet        string `json:"facet,omitempty" desc:"Only items with this facet, e.g. subject"`
	Value        string `json:"value,omitempty" desc:"With facet (or alone), only items with this facet value"`
	NeedsLicence bool   `json:"needs_licence,omitempty" desc:"Only items with no licence recorded yet (older libraries)"`
	AddedSince   int64  `json:"added_since,omitempty" desc:"Only items added at or after this time (Unix milliseconds), e.g. the since of library.add"`
	LicenceType  string `json:"licence_type,omitempty" desc:"Only items with this licence type"`
	LicenceKind  string `json:"licence_kind,omitempty" enum:"free,open,read,personal" desc:"Only items whose licence is of this kind: free (Free to use), open (Open, with credit), read (Free to read) or personal (Personal copy, which includes items with no licence yet)"`
	Type         string `json:"type,omitempty" desc:"Only books of this type (see facet.vocabulary), or none for books with no type yet"`
	Tradition    string `json:"tradition,omitempty" desc:"Only books in this tradition, or none for books with no tradition yet"`
	SetBy        string `json:"set_by,omitempty" enum:"auto,user" desc:"Only books whose type or tradition was set automatically (auto) or by the user"`
	Language     string `json:"language,omitempty" desc:"Only books in this language, e.g. en"`
	YearFrom     int    `json:"year_from,omitempty" desc:"Only books published in or after this year"`
	YearTo       int    `json:"year_to,omitempty" desc:"Only books published in or before this year"`
	CollectionID string `json:"collection_id,omitempty" desc:"Only books in this collection: one of yours, or a built-in grouping from collection.list"`
	Limit        int    `json:"limit,omitempty" desc:"Most items to return (default 100, at most 1000)"`
	Offset       int    `json:"offset,omitempty" desc:"How many books to skip, for paging"`

	authorExact string // set by built-in groupings: a credited person's whole name
	authorAny   bool   // set by the Author grouping: has a credited person
}

type ItemSummary struct {
	ID              string           `json:"id"`
	Kind            string           `json:"kind"`
	Title           string           `json:"title"`
	Subtitle        string           `json:"subtitle,omitempty"`
	Year            int              `json:"year,omitempty"`
	Language        string           `json:"language,omitempty"`
	Authors         []string         `json:"authors"`
	Status          string           `json:"status" enum:"online,offline,missing" desc:"online: a file can be opened now; offline: its folder's drive is not mounted; missing: its files are gone"`
	Licence         string           `json:"licence" desc:"Licence type"`
	LicenceName     string           `json:"licence_name" desc:"The licence in plain words: Free to use, Open with credit, Free to read or Personal copy"`
	LicenceKind     licence.KindInfo `json:"licence_kind" desc:"The licence as one of four kinds, with its sentence and tags"`
	LicenceOrigin   string           `json:"licence_origin" enum:"file,default,user" desc:"file: from the book's own details; default: none stated; user: set by the user"`
	Suggested       *licence.Licence `json:"suggested_licence,omitempty" desc:"When no licence is recorded yet, the one the item will get"`
	Type            string           `json:"type,omitempty" desc:"The book type in plain words, such as Commentary (New Testament)"`
	TypeBy          string           `json:"type_by,omitempty" enum:"auto,user" desc:"auto: set from the book details; user: chosen by the user"`
	TypeReason      string           `json:"type_reason,omitempty" desc:"Why the type was set automatically"`
	Tradition       string           `json:"tradition,omitempty"`
	TraditionBy     string           `json:"tradition_by,omitempty" enum:"auto,user"`
	TraditionReason string           `json:"tradition_reason,omitempty" desc:"Why the tradition was set automatically"`
}

type ItemsResult struct {
	Items []ItemSummary `json:"items"`
	Total int           `json:"total" desc:"Matching items before paging"`
}

func listItems(ctx context.Context, env *command.Env, p ItemsParams) (ItemsResult, error) {
	if err := needStore(env); err != nil {
		return ItemsResult{}, err
	}
	folders, err := online(ctx, env.Store)
	if err != nil {
		return ItemsResult{}, err
	}
	return store.Read[ItemsResult](ctx, env.Store, "library.items", struct {
		ItemsParams
		Folders map[string]string `json:"folders"`
	}{p, folders})
}

// online is where each library folder that can be reached now is, found by a quick check of each
// marker.
func online(ctx context.Context, s *store.Store) (map[string]string, error) {
	rows, err := queryFolders(ctx, s, "WHERE deleted_at IS NULL")
	if err != nil {
		return nil, err
	}
	l, err := newLocator(ctx, s, false)
	if err != nil {
		return nil, err
	}
	out := map[string]string{}
	for _, f := range rows {
		if path := l.find(f); path != "" {
			out[f.id] = path
		}
	}
	return out, nil
}

// Item details ---------------------------------------------------------------------------------

type File struct {
	ID       string `json:"id"`
	FolderID string `json:"folder_id"`
	RelPath  string `json:"rel_path" desc:"Path within the library folder, with / separators"`
	Format   string `json:"format"`
	Size     int64  `json:"size"`
	SHA256   string `json:"sha256"`
	Online   bool   `json:"online"`
	Path     string `json:"path,omitempty" desc:"Full path, when the folder is online"`
}

type ItemPerson struct {
	ID       string `json:"id"`
	Name     string `json:"name"`
	SortName string `json:"sort_name"`
	Role     string `json:"role"`
}

type Item struct {
	ID          string           `json:"id"`
	Kind        string           `json:"kind"`
	Title       string           `json:"title"`
	Subtitle    string           `json:"subtitle,omitempty"`
	Language    string           `json:"language,omitempty"`
	Year        int              `json:"year,omitempty"`
	Publisher   string           `json:"publisher,omitempty"`
	Series      string           `json:"series,omitempty"`
	SeriesNo    string           `json:"series_no,omitempty"`
	ISBN        string           `json:"isbn,omitempty"`
	Source      string           `json:"source"`
	SourceRef   string           `json:"source_ref,omitempty"`
	ModuleID    string           `json:"module_id,omitempty"`
	CreatedAt   int64            `json:"created_at"`
	UpdatedAt   int64            `json:"updated_at"`
	Status      string           `json:"status" enum:"online,offline,missing"`
	Files       []File           `json:"files"`
	People      []ItemPerson     `json:"people"`
	Facets      []Facet          `json:"facets"`
	Licence     *licence.Licence `json:"licence" desc:"The item's licence; its origin says whether it came from the book's own details, the default or the user"`
	LicenceName string           `json:"licence_name" desc:"The licence in plain words"`
	LicenceKind licence.KindInfo `json:"licence_kind" desc:"The licence as one of four kinds, with its sentence and tags"`
	Suggested   *licence.Licence `json:"suggested_licence,omitempty" desc:"When no licence is recorded yet, the one the item will get"`
}

func getItem(ctx context.Context, env *command.Env, p IDParams) (Item, error) {
	if err := needStore(env); err != nil {
		return Item{}, err
	}
	return loadItem(ctx, env.Store, p.ID)
}

func loadItem(ctx context.Context, s *store.Store, id string) (Item, error) {
	folders, err := online(ctx, s)
	if err != nil {
		return Item{}, err
	}
	return store.Read[Item](ctx, s, "library.item", map[string]any{"id": id, "folders": folders})
}

// queryRows runs a query and returns every row as column values.
func queryRows(ctx context.Context, s *store.Store, q string, args ...any) ([]store.Row, error) {
	rows, err := s.Query(ctx, q, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	cols, err := rows.Columns()
	if err != nil {
		return nil, err
	}
	var out []store.Row
	for rows.Next() {
		vals := make([]any, len(cols))
		ptrs := make([]any, len(cols))
		for i := range vals {
			ptrs[i] = &vals[i]
		}
		if err := rows.Scan(ptrs...); err != nil {
			return nil, err
		}
		r := store.Row{}
		for i, c := range cols {
			r[c] = vals[i]
		}
		out = append(out, r)
	}
	return out, rows.Err()
}
