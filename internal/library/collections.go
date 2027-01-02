package library

// Collections and built-in groupings are made and counted by the Rust core
// (core/src/commands/library/collections.rs); this file describes the commands to the app.

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// CollectionRule is the rule format, version 1. A book matches when it meets every condition given;
// a condition left out matches any book. At least one condition is needed.
type CollectionRule struct {
	Version     int    `json:"version,omitempty" desc:"The rule format; 1 (the default)"`
	Type        string `json:"type,omitempty" desc:"Book type, such as Commentary (New Testament), or none for books with no type yet"`
	Tradition   string `json:"tradition,omitempty" desc:"Tradition, or none for books with no tradition yet"`
	Author      string `json:"author,omitempty" desc:"Text in a credited person's name"`
	Text        string `json:"text,omitempty" desc:"Text in the title or subtitle"`
	Language    string `json:"language,omitempty" desc:"Language code, such as en"`
	YearFrom    int    `json:"year_from,omitempty" desc:"Published in or after this year"`
	YearTo      int    `json:"year_to,omitempty" desc:"Published in or before this year"`
	FolderID    string `json:"folder_id,omitempty" desc:"Has a file in this library folder"`
	Licence     string `json:"licence,omitempty" desc:"Licence type, such as public_domain (older rules; licence_kind is simpler)"`
	LicenceKind string `json:"licence_kind,omitempty" enum:"free,open,read,personal" desc:"Licence kind: free (Free to use), open (Open, with credit), read (Free to read) or personal (Personal copy)"`
}

// Node is one entry in the collections tree.
type Node struct {
	ID          string          `json:"id" desc:"A built-in grouping (b:...) or one of your collections"`
	Name        string          `json:"name"`
	Kind        string          `json:"kind" enum:"builtin,manual,rule" desc:"builtin: computed from book details; manual: hand-picked; rule: books that match a rule"`
	Count       int             `json:"count" desc:"Books in it"`
	ParentID    string          `json:"parent_id,omitempty"`
	Position    int             `json:"position,omitempty"`
	Rule        *CollectionRule `json:"rule,omitempty"`
	Children    []*Node         `json:"children,omitempty"`
	HasChildren bool            `json:"has_children,omitempty" desc:"Children exist but were not listed (authors, unless asked for)"`
}

type ListParams struct {
	Authors bool `json:"authors,omitempty" desc:"Also list every author under Author (can be long)"`
}

type ListResult struct {
	Tree []*Node `json:"tree" desc:"All books, then Type, Tradition, Year and Author, then your collections, each with its book count"`
}

// collection.items --------------------------------------------------------------------------------

type CollectionItemsParams struct {
	CollectionID string `json:"collection_id" required:"true" desc:"One of your collections, or a built-in grouping from collection.list"`
	Limit        int    `json:"limit,omitempty" desc:"Most items to return (default 100, at most 1000)"`
	Offset       int    `json:"offset,omitempty" desc:"How many books to skip, for paging"`
}

// collection.create -------------------------------------------------------------------------------

type CreateParams struct {
	Name     string          `json:"name" required:"true" desc:"The collection's name"`
	ParentID string          `json:"parent_id,omitempty" desc:"Put it inside this collection of yours; omit for the top level"`
	Rule     *CollectionRule `json:"rule,omitempty" desc:"Make a collection of the books matching this rule; omit for a hand-picked one"`
	ItemIDs  []string        `json:"item_ids,omitempty" desc:"For a hand-picked collection: books to start with"`
}

type CollectionResult struct {
	ID       string          `json:"id"`
	Name     string          `json:"name"`
	Kind     string          `json:"kind" enum:"manual,rule"`
	ParentID string          `json:"parent_id,omitempty"`
	Rule     *CollectionRule `json:"rule,omitempty"`
	Count    int             `json:"count" desc:"Books in it"`
}

// collection.update -------------------------------------------------------------------------------

type UpdateParams struct {
	ID       string          `json:"id" required:"true" desc:"The collection's id"`
	Name     *string         `json:"name,omitempty" desc:"A new name"`
	ParentID *string         `json:"parent_id,omitempty" desc:"Move it inside this collection; an empty text moves it to the top level"`
	Rule     *CollectionRule `json:"rule,omitempty" desc:"A new rule, for a collection made by rule"`
	Move     string          `json:"move,omitempty" enum:"up,down" desc:"Move it up or down among the collections beside it"`
}

// collection.delete -------------------------------------------------------------------------------

type DeleteParams struct {
	ID string `json:"id" required:"true" desc:"The collection's id"`
}

type DeleteResult struct {
	Deleted int `json:"deleted" desc:"Collections deleted: this one and any inside it"`
}

// collection.add and collection.remove ------------------------------------------------------------

type MembersParams struct {
	CollectionID string   `json:"collection_id" required:"true" desc:"A hand-picked collection of yours"`
	ItemIDs      []string `json:"item_ids" required:"true" desc:"The ids of the books"`
}

type MembersResult struct {
	Changed int `json:"changed" desc:"Books added or removed"`
	Count   int `json:"count" desc:"Books now in the collection"`
}

// collection.preview ------------------------------------------------------------------------------

type PreviewParams struct {
	Rule  CollectionRule `json:"rule" required:"true" desc:"The collection rule to try"`
	Limit int            `json:"limit,omitempty" desc:"Most examples to return (default 5, at most 50)"`
}

type Example struct {
	ID      string   `json:"id"`
	Title   string   `json:"title"`
	Authors []string `json:"authors"`
	Year    int      `json:"year,omitempty"`
}

type PreviewResult struct {
	Count    int       `json:"count" desc:"Books the rule matches"`
	Examples []Example `json:"examples" desc:"Some of them"`
}

const builtinAll = "b:all" // the grouping of every book

// coreRead and coreWrite run a command in the Rust core.
func coreRead[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Read[T](ctx, env.Store, name, params)
}

func coreWrite[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Write[T](ctx, env.Store, name, params)
}

func collectionList(ctx context.Context, env *command.Env, p ListParams) (ListResult, error) {
	return coreRead[ListResult](ctx, env, "collection.list", p)
}

func collectionCreate(ctx context.Context, env *command.Env, p CreateParams) (CollectionResult, error) {
	return coreWrite[CollectionResult](ctx, env, "collection.create", p)
}

func collectionUpdate(ctx context.Context, env *command.Env, p UpdateParams) (CollectionResult, error) {
	return coreWrite[CollectionResult](ctx, env, "collection.update", p)
}

func collectionDelete(ctx context.Context, env *command.Env, p DeleteParams) (DeleteResult, error) {
	return coreWrite[DeleteResult](ctx, env, "collection.delete", p)
}

func collectionAdd(ctx context.Context, env *command.Env, p MembersParams) (MembersResult, error) {
	return coreWrite[MembersResult](ctx, env, "collection.add", p)
}

func collectionRemove(ctx context.Context, env *command.Env, p MembersParams) (MembersResult, error) {
	return coreWrite[MembersResult](ctx, env, "collection.remove", p)
}

func collectionPreview(ctx context.Context, env *command.Env, p PreviewParams) (PreviewResult, error) {
	return coreRead[PreviewResult](ctx, env, "collection.preview", p)
}

func collectionItems(ctx context.Context, env *command.Env, p CollectionItemsParams) (ItemsResult, error) {
	return listItems(ctx, env, ItemsParams{CollectionID: p.CollectionID, Limit: p.Limit, Offset: p.Offset})
}

// CollectionItemIDs lists the IDs of the books in a collection or built-in grouping, for the search
// filter.
func CollectionItemIDs(ctx context.Context, s *store.Store, id string) ([]string, error) {
	return store.Read[[]string](ctx, s, "collection.item_ids", map[string]any{"id": id})
}
