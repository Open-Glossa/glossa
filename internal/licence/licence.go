// Package licence holds each library item's licence and decides what printing, exporting and
// sharing it allows. Limits come from the licence the user confirmed at import, not from a single
// rule for every book. The decisions are made by the Rust core (core/src/licence); this package has
// the types and asks it.
package licence

type Type string

const (
	PublicDomain     Type = "public_domain"
	CreativeCommons  Type = "creative_commons"
	OpenOther        Type = "open_other"
	PersonalPurchase Type = "personal_purchase"
	OwnWork          Type = "own_work"
	Unknown          Type = "unknown"
)

// Types lists every licence type. The interface offers four of them in plain words (Plain).
var Types = []Type{PublicDomain, CreativeCommons, OpenOther, PersonalPurchase, OwnWork, Unknown}

// Limit caps how much of an item one print or export may include. A zero field is not a limit; a
// nil *Limit means no limit at all.
type Limit struct {
	Pages   int     `json:"pages,omitempty" desc:"The most that may be used, in pages"`
	Percent float64 `json:"percent,omitempty" desc:"The most that may be used, as a percentage of the work"`
}

// DefaultPersonalLimit applies to purchased and unknown items until the user sets their own.
var DefaultPersonalLimit = Limit{Percent: 10}

type Licence struct {
	Type           Type    `json:"type" desc:"The kind of licence, such as public_domain"`
	SPDX           string  `json:"spdx,omitempty" desc:"The SPDX identifier, which is an outside format's own field"` // SPDX or Creative Commons ID, e.g. CC-BY-SA-4.0
	RightsHolder   string  `json:"rights_holder,omitempty" desc:"Who holds the rights"`
	URL            string  `json:"url,omitempty" desc:"Where the licence terms are"`
	Attribution    string  `json:"attribution,omitempty" desc:"The credit line to show"`
	Print          *Limit  `json:"print_limit,omitempty" desc:"How much may be printed"`
	Export         *Limit  `json:"export_limit,omitempty" desc:"How much may be exported"`
	Commercial     bool    `json:"commercial_allowed" desc:"True if commercial use is allowed"`
	Share          bool    `json:"share_allowed" desc:"True if it may be shared"`   // may a copy of the file be given to others
	Store          bool    `json:"store_allowed" desc:"True if a copy may be kept"` // may the file be kept in the library
	Confirmed      bool    `json:"confirmed_by_user" desc:"True if the person confirmed the licence"`
	AIUse          AIUse   `json:"ai_use,omitempty" enum:"allowed,local,none" desc:"May the text go to an AI model: allowed, local (only a model on this computer) or none. Empty means from the kind"`
	AIWords        string  `json:"ai_words,omitempty" desc:"The words about AI that the rights text or terms contain, word for word"`
	AIConfirmed    string  `json:"ai_confirmed,omitempty" desc:"The date the person confirmed they have permission from the rights holder to send more than the kind gives"`
	AICapPercent   float64 `json:"ai_cap_percent,omitempty" desc:"The most of the work, in percent, that may go to online AI models in ai_cap_days. Empty means 5"`
	AICapDays      int     `json:"ai_cap_days,omitempty" desc:"The days the cap is counted over. Empty means 30"`
	AICapConfirmed string  `json:"ai_cap_confirmed,omitempty" desc:"The date the person confirmed permission from the rights holder for a looser cap"`
	Origin         string  `json:"origin,omitempty" desc:"Where the licence came from: FromFile, ByDefault or ByUser"` // FromFile, ByDefault or ByUser
}

// Defaults returns the starting licence the import prompt shows for a type. The user confirms or
// changes it before it is saved.
func Defaults(t Type, spdx string) (Licence, error) {
	return ask[Licence]("licence.defaults", map[string]any{"type": t, "spdx": spdx})
}

// NeedsAttribution reports whether copies must credit the rights holder.
func (l Licence) NeedsAttribution() bool { return l.describe().NeedsAttribution }

// AttributionLine is the credit printed with any copy, or "" when none is needed.
func (l Licence) AttributionLine() string { return l.describe().Attribution }

type Action string

const (
	Print  Action = "print"
	Export Action = "export"
	Share  Action = "share"
)

// Request describes something the user wants to do with an item.
type Request struct {
	Action     Action `json:"action" desc:"What is wanted: print, export or share"`
	Pages      int    `json:"pages,omitempty" desc:"How many pages are wanted"`         // pages the print or export would include
	TotalPages int    `json:"total_pages,omitempty" desc:"How many pages the work has"` // pages in the whole item, for percentage limits
	Commercial bool   `json:"commercial,omitempty" desc:"True if the use is commercial"`
}

type Decision struct {
	Allowed     bool   `json:"allowed"`
	MaxPages    int    `json:"max_pages,omitempty"` // the most this licence allows, when limited
	Attribution string `json:"attribution,omitempty"`
	Reason      string `json:"reason,omitempty"`
	Confirm     bool   `json:"confirm,omitempty"` // the licence was never confirmed; ask the user
}

// Check decides whether the licence allows a request.
func (l Licence) Check(r Request) Decision {
	return answer[Decision]("licence.check", map[string]any{"licence": l, "request": r})
}
