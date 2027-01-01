package licence

// Kind is what the interface shows for a licence: one of four plain kinds, each with a sentence of
// what you may do. It only describes a licence. What a licence permits is still decided by its type,
// flags and limits (Check, and the assistant's gate), never by its kind.
type Kind string

const (
	KindFree     Kind = "free"     // Free to use: public domain, CC0, your own work
	KindOpen     Kind = "open"     // Open, with credit: CC BY, CC BY-SA, other open licences
	KindRead     Kind = "read"     // Free to read: read, quote and share as it is
	KindPersonal Kind = "personal" // Personal copy: for you only, quotes limited
)

// Kinds lists the four kinds, most open first.
var Kinds = []Kind{KindFree, KindOpen, KindRead, KindPersonal}

type kindWords struct {
	Name     string   `json:"name"`
	Sentence string   `json:"sentence"`
	Tags     []string `json:"tags"`
}

func (k Kind) words() kindWords {
	return answer[kindWords]("licence.kind_words", map[string]any{"kind": k})
}

// Name is the kind in words.
func (k Kind) Name() string { return k.words().Name }

// Sentence says what the kind lets you do.
func (k Kind) Sentence() string { return k.words().Sentence }

// The small tags shown after a kind, only when they apply.
const (
	TagCredit      = "credit"
	TagSameLicence = "same licence"
	TagNoChanges   = "no changes"
	TagNotForSale  = "not for sale"
	TagAINone      = "AI never sent"
	TagAILocal     = "AI on this computer only"
)

// KindInfo is a licence's kind with its words, as the API returns it (field licence_kind).
type KindInfo struct {
	Kind     Kind     `json:"kind" enum:"free,open,read,personal" desc:"free: Free to use; open: Open, with credit; read: Free to read; personal: Personal copy"`
	Name     string   `json:"name" desc:"The kind's name, such as Free to use"`
	Sentence string   `json:"sentence" desc:"One sentence of what the kind lets you do"`
	Tags     []string `json:"tags" desc:"The conditions that apply, such as credit, same licence, no changes, not for sale, quote limit 5 pages, AI never sent"`

	AI          AIUse  `json:"ai" enum:"allowed,local,none" desc:"The rule for sending the text to an AI model: allowed, local (only a model on this computer) or none"`
	AILine      string `json:"ai_line" desc:"The AI rule in one line, such as AI: never sent"`
	AIWords     string `json:"ai_words,omitempty" desc:"The words about AI in the rights text or terms, word for word"`
	AIConfirmed string `json:"ai_confirmed,omitempty" desc:"The date the person confirmed permission from the rights holder"`

	AICapPercent float64 `json:"ai_cap_percent,omitempty" desc:"The most of the work, in percent, that may go to online AI models in ai_cap_days; left out for a work with no cap"`
	AICapDays    int     `json:"ai_cap_days,omitempty" desc:"The days the cap is counted over"`
}

// Info returns the licence's kind, its words and its tags.
func (l Licence) Info() KindInfo { return l.describe().Info }

// WorkInfo is Info for the text of a Bible or reference work. The gate has never held such text back as a personal copy:
// it goes to any model within the quoting limit unless the licence states a stricter AI rule (AIStated), so the line says that.
func (l Licence) WorkInfo() KindInfo { return l.describe().WorkInfo }

// Kind works out which of the four kinds the licence is shown as. It is worked out each time, so
// records need no migration. When the licence does not say enough, the narrower kind is chosen: a
// licence is never shown as giving more than it does.
func (l Licence) Kind() Kind { return l.describe().Info.Kind }

// Tags lists the conditions of this licence, only those that apply.
func (l Licence) Tags() []string { return l.describe().Info.Tags }

// FromKind is the starting licence for choosing a kind: today's Defaults for the matching type, so
// choosing a kind never gives more than choosing that type did. spdx may name the exact licence;
// one that does not fit the kind is ignored.
func FromKind(k Kind, spdx string) (Licence, error) {
	return ask[Licence]("licence.from_kind", map[string]any{"kind": k, "spdx": spdx})
}
