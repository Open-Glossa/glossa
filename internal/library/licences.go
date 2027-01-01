package library

import (
	"context"
	"encoding/json"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// suggest is the licence an item gets when the user has not chosen one: the one its own rights
// statement names, or a personal copy.
func suggest(rights string) licence.Licence { return licence.Detect(rights) }

type SetLicenceParams struct {
	ItemIDs      []string       `json:"item_ids,omitempty" desc:"Items to set; or use pending"`
	Pending      bool           `json:"pending,omitempty" desc:"Apply to every item with no licence decided yet"`
	FolderID     string         `json:"folder_id,omitempty" desc:"With pending, only items in this library folder"`
	UseSuggested bool           `json:"use_suggested,omitempty" desc:"Give each item the licence suggested by its own metadata instead of type"`
	Type         string         `json:"type,omitempty" enum:"public_domain,creative_commons,open_other,personal_purchase,own_work,unknown" desc:"The kind of licence, such as public_domain"`
	SPDX         string         `json:"spdx,omitempty" desc:"SPDX or Creative Commons ID, e.g. CC-BY-SA-4.0"`
	RightsHolder string         `json:"rights_holder,omitempty" desc:"Who holds the rights"`
	URL          string         `json:"url,omitempty" desc:"Where the licence terms are"`
	Attribution  string         `json:"attribution,omitempty" desc:"The credit line to show"`
	PrintLimit   *licence.Limit `json:"print_limit,omitempty" desc:"Most of the item one print may include; omit for the type's default"`
	ExportLimit  *licence.Limit `json:"export_limit,omitempty" desc:"How much may be exported"`
	NoLimits     bool           `json:"no_limits,omitempty" desc:"Remove print and export limits"`
	Commercial   *bool          `json:"commercial_allowed,omitempty" desc:"True if commercial use is allowed"`
	Share        *bool          `json:"share_allowed,omitempty" desc:"True if it may be shared"`
	Store        *bool          `json:"store_allowed,omitempty" desc:"True if a copy may be kept"`
	AIUse        string         `json:"ai_use,omitempty" enum:"allowed,local,none" desc:"May the text go to an AI model: allowed, local (only a model on this computer) or none. Alone, it changes only this rule"`
	AICapPercent float64        `json:"ai_cap_percent,omitempty" desc:"The most of the work, in percent, that may go to online AI models in ai_cap_days (default 5). Alone, it changes only the cap"`
	AICapDays    int            `json:"ai_cap_days,omitempty" desc:"The days the cap is counted over (default 30)"`
	AIPermission bool           `json:"ai_permission,omitempty" desc:"With ai_use that sends more than the licence's rule now does, or a looser cap: the person confirms they have permission from the rights holder. Recorded with the date. Not needed for their own work"`
}

type SetLicenceResult struct {
	Updated int `json:"updated" desc:"Items whose licence was recorded"`
}

func setLicence(ctx context.Context, env *command.Env, p SetLicenceParams) (SetLicenceResult, error) {
	if err := needStore(env); err != nil {
		return SetLicenceResult{}, err
	}
	return store.Write[SetLicenceResult](ctx, env.Store, "library.set_licence", struct {
		SetLicenceParams
		Today string `json:"today"`
	}{p, time.Now().Format("2006-01-02")})
}

func rightsOf(ctx context.Context, s *store.Store, items []string) (map[string]string, error) {
	out := map[string]string{}
	if len(items) == 0 {
		return out, nil
	}
	marks, args := in(items)
	rows, err := queryRows(ctx, s, `SELECT item_id, value FROM item_facets WHERE facet = 'rights' AND item_id IN (`+marks+`)`, args...)
	if err != nil {
		return nil, err
	}
	for _, r := range rows {
		out[str(r["item_id"])] = str(r["value"])
	}
	return out, nil
}

func licenceFromRow(r store.Row) licence.Licence {
	l := licence.Licence{Type: licence.Type(str(r["type"])), SPDX: str(r["spdx_or_cc"]),
		RightsHolder: str(r["rights_holder"]), URL: str(r["licence_url"]), Attribution: str(r["attribution_text"]),
		Commercial: num(r["commercial_allowed"]) == 1, Share: num(r["share_allowed"]) == 1,
		Store: num(r["store_allowed"]) == 1, Confirmed: num(r["confirmed_by_user"]) == 1, Origin: str(r["origin"]),
		AIUse: licence.AIUse(str(r["ai_use"])), AIWords: str(r["ai_words"]), AIConfirmed: str(r["ai_confirmed"]),
		AICapPercent: floatOf(r["ai_cap_percent"]), AICapDays: int(num(r["ai_cap_days"])), AICapConfirmed: str(r["ai_cap_confirmed"])}
	for dst, col := range map[**licence.Limit]string{&l.Print: "print_limit", &l.Export: "export_limit"} {
		if s := str(r[col]); s != "" {
			var lim licence.Limit
			if json.Unmarshal([]byte(s), &lim) == nil {
				*dst = &lim
			}
		}
	}
	return l
}

// fillDefaults gives every item in a folder that has no licence row the licence its own details
// name, or a personal copy. Licences already recorded, above all the user's, are left alone.
func fillDefaults(ctx context.Context, s *store.Store, cmd, folderID string) (int, error) {
	var n int
	err := s.WriteCommandAs(ctx, cmd, "library.fill_licences", map[string]any{"folder_id": folderID}, &n)
	return n, err
}

func floatOf(v any) float64 {
	f, _ := v.(float64)
	return f
}
