package licence

// AIUse is a licence's rule for sending a work's text to an AI model (field ai_use).
type AIUse string

const (
	AIAllowed AIUse = "allowed" // may go to any model, within the quoting limit
	AILocal   AIUse = "local"   // only to a model on this computer
	AINone    AIUse = "none"    // never sent to a model
)

// AIUses lists the rules, most open first.
var AIUses = []AIUse{AIAllowed, AILocal, AINone}

// Valid reports whether u is one of the three rules.
func (u AIUse) Valid() bool { return u == AIAllowed || u == AILocal || u == AINone }

// AI is the rule that holds for the licence's book, as the gate applies it. A rule that sends more
// than the kind gives (a personal copy marked "allowed") holds only when the person confirmed
// permission from the rights holder, or the work is their own; words read from a file never loosen.
func (l Licence) AI() AIUse { return l.describe().AI }

// AIStated is the rule the licence states itself, for text of Bibles and reference works, which the gate
// has never held back as personal copies: only a stated rule that sends less than "allowed" counts, and
// an empty one gives "allowed".
func (l Licence) AIStated() AIUse { return l.describe().AIStated }

// AILine is the rule in one line.
func (l Licence) AILine() string { return l.describe().Info.AILine }

// WithAI returns the licence with the person's rule. A rule that sends less than the one now holding
// can always be set. One that sends more is accepted for the person's own work, or when they confirm
// they have permission from the rights holder; the confirmation is recorded with its date (today,
// as 2006-01-02).
func (l Licence) WithAI(use AIUse, permission bool, today string) (Licence, error) {
	return l.withAI(false, use, permission, today)
}

// WithWorkAI is WithAI for a Bible or reference work, whose rule in force is AIStated.
func (l Licence) WithWorkAI(use AIUse, permission bool, today string) (Licence, error) {
	return l.withAI(true, use, permission, today)
}

func (l Licence) withAI(work bool, use AIUse, permission bool, today string) (Licence, error) {
	out, err := ask[Licence]("licence.with_ai", map[string]any{"licence": l, "work": work, "ai_use": use,
		"permission": permission, "today": today})
	if err != nil {
		return l, err
	}
	return out, nil
}

// ReadAI looks in a rights statement or terms for words about AI: use of the text by AI, machine learning,
// training, or text and data mining (TDM). Words forbidding or reserving it give none; words plainly allowing
// it give allowed; any other mention gives local, until the person confirms. words holds the sentences that
// were read, word for word. use is empty when the text says nothing about AI.
func ReadAI(text string) (use AIUse, words string) {
	r := answer[struct {
		Use   AIUse  `json:"use"`
		Words string `json:"words"`
	}]("licence.read_ai", map[string]any{"text": text})
	return r.Use, r.Words
}

// WithAIWords adds what ReadAI finds in text to the licence. Words that allow it are kept as a record
// but never send more than the kind gives (see AI); a licence the person set is not changed.
func (l Licence) WithAIWords(text string) Licence {
	return answer[Licence]("licence.with_ai_words", map[string]any{"licence": l, "text": text})
}
