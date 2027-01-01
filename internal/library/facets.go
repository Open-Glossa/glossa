package library

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Types and traditions are item facets named "type" and "tradition", one value each. A value set
// automatically has origin metadata (or bisac) and carries its reason; a value the user chose has
// origin user, always wins and is never changed by a scan or by facet.suggest. The Rust core does
// the work (core/src/commands/library/facets.rs).

const (
	facetType      = "type"
	facetTradition = "tradition"
)

// current is a facet value an item has now.
type current struct{ value, origin, reason string }

// currentFacets returns, for each item, its rows of one facet.
func currentFacets(ctx context.Context, s *store.Store, facet string, ids []string) (map[string][]current, error) {
	out := map[string][]current{}
	if len(ids) == 0 {
		return out, nil
	}
	marks, args := in(ids)
	rows, err := queryRows(ctx, s, `SELECT item_id, value, origin, reason FROM item_facets WHERE facet = ? AND item_id IN (`+marks+`)`,
		append([]any{facet}, args...)...)
	for _, r := range rows {
		id := str(r["item_id"])
		out[id] = append(out[id], current{str(r["value"]), str(r["origin"]), str(r["reason"])})
	}
	return out, err
}

type Rule struct {
	ID        string `json:"id"`
	Facet     string `json:"facet" enum:"tradition"`
	Field     string `json:"field" enum:"author,publisher,series,folder" desc:"What the rule looks at"`
	Text      string `json:"text" desc:"Words to look for, ignoring capitals"`
	Value     string `json:"value" desc:"The tradition books that match belong to"`
	CreatedAt int64  `json:"created_at"`
}

// ApplyResult counts what an automatic pass did.
type ApplyResult struct {
	Typed      int       `json:"typed" desc:"Books given a type"`
	Traditions int       `json:"traditions" desc:"Books given a tradition by a rule"`
	Unsure     int       `json:"unsure" desc:"Books nothing pointed to a type for; they are left without one"`
	KeptYours  int       `json:"kept_yours" desc:"Books left alone because you chose for them"`
	Examples   []Applied `json:"examples" desc:"Some of the types set, with the reason"`
}

// Applied is one automatic choice, with its reason.
type Applied struct {
	ItemID     string  `json:"item_id"`
	Title      string  `json:"title"`
	Facet      string  `json:"facet"`
	Value      string  `json:"value"`
	Confidence float64 `json:"confidence,omitempty"`
	Reason     string  `json:"reason"`
}

// autoNew is called after a scan with the items it added.
func autoNew(ctx context.Context, s *store.Store, cmd string, ids []string) (ApplyResult, error) {
	res := ApplyResult{Examples: []Applied{}}
	if len(ids) == 0 {
		return res, nil
	}
	err := s.WriteCommandAs(ctx, cmd, "facet.auto", map[string]any{"ids": ids}, &res)
	return res, err
}

// Vocabulary ---------------------------------------------------------------------------------------

type VocabularyResult struct {
	Types      []string `json:"types" desc:"The types a book can have, in plain words"`
	Traditions []string `json:"traditions" desc:"The traditions on your list"`
}

func vocabulary(ctx context.Context, env *command.Env, _ struct{}) (VocabularyResult, error) {
	if env.Store == nil {
		return VocabularyResult{Types: BookTypes, Traditions: DefaultTraditions}, nil
	}
	return store.Read[VocabularyResult](ctx, env.Store, "facet.vocabulary", nil)
}

type TraditionsParams struct {
	Action string `json:"action,omitempty" enum:"list,add,remove" desc:"list (the default), add a tradition to the list, or remove one from it"`
	Name   string `json:"name,omitempty" desc:"The tradition, for add and remove"`
}

type TraditionsResult struct {
	Traditions []string `json:"traditions"`
}

func editTraditions(ctx context.Context, env *command.Env, p TraditionsParams) (TraditionsResult, error) {
	if err := needStore(env); err != nil {
		return TraditionsResult{}, err
	}
	return store.Write[TraditionsResult](ctx, env.Store, "facet.traditions", p)
}

// facet.suggest ------------------------------------------------------------------------------------

type SuggestParams struct {
	ItemIDs  []string `json:"item_ids,omitempty" desc:"Books to look at; omit for every book (or every book in folder_id)"`
	FolderID string   `json:"folder_id,omitempty" desc:"Only books with a file in this library folder"`
	Redo     bool     `json:"redo,omitempty" desc:"Also redo types and traditions that were set automatically before; ones you chose are never changed"`
	Preview  bool     `json:"preview,omitempty" desc:"Show what would be set without setting it"`
}

func suggestFacets(ctx context.Context, env *command.Env, p SuggestParams) (ApplyResult, error) {
	if err := needStore(env); err != nil {
		return ApplyResult{}, err
	}
	return store.Write[ApplyResult](ctx, env.Store, "facet.suggest", p)
}

// facet.set ----------------------------------------------------------------------------------------

type SetParams struct {
	ItemIDs   []string `json:"item_ids" required:"true" desc:"The books to change"`
	Type      *string  `json:"type,omitempty" desc:"The type to give them; an empty text goes back to automatic. Leave out to keep the type as it is"`
	Tradition *string  `json:"tradition,omitempty" desc:"The tradition to give them (added to your list if new); an empty text goes back to automatic"`
}

type SetResult struct {
	Updated int `json:"updated" desc:"Books changed"`
}

func setFacets(ctx context.Context, env *command.Env, p SetParams) (SetResult, error) {
	if err := needStore(env); err != nil {
		return SetResult{}, err
	}
	return store.Write[SetResult](ctx, env.Store, "facet.set", p)
}

// facet.rules --------------------------------------------------------------------------------------

type RulesParams struct {
	Action string `json:"action,omitempty" enum:"list,add,remove,apply" desc:"list (the default); add a rule; remove one; or apply all rules again"`
	ID     string `json:"id,omitempty" desc:"The rule, for remove"`
	Field  string `json:"field,omitempty" enum:"author,publisher,series,folder" desc:"For add: what the rule looks at"`
	Text   string `json:"text,omitempty" desc:"For add: words to look for, ignoring capitals"`
	Value  string `json:"value,omitempty" desc:"For add: the tradition matching books belong to (added to your list if new)"`
}

type RulesResult struct {
	Rules   []Rule `json:"rules"`
	Applied int    `json:"applied" desc:"Books whose tradition was set by the rules just now"`
	Summary string `json:"summary" desc:"One line saying what happened"`
}

func editRules(ctx context.Context, env *command.Env, p RulesParams) (RulesResult, error) {
	if err := needStore(env); err != nil {
		return RulesResult{}, err
	}
	return store.Write[RulesResult](ctx, env.Store, "facet.rules", p)
}

func flt(v any) float64 {
	f, _ := v.(float64)
	return f
}

// chosen picks the value to show for a facet: the user's if there is one, else the automatic one.
func chosen(cur []current) (value, by, reason string) {
	for _, c := range cur {
		if c.origin == "user" {
			return c.value, "user", ""
		}
	}
	if len(cur) > 0 {
		return cur[0].value, "auto", cur[0].reason
	}
	return "", "", ""
}
