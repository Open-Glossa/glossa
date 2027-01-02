package licence

import "strconv"

// The rolling cap on how much of a work may go to online AI models (T118, ADR 0029).
const (
	DefaultAICapPercent = 5.0 // of the work
	DefaultAICapDays    = 30  // in any stretch of this many days
)

// AICapped reports whether the work's text counts against the cap: a Free to read or Personal copy
// work, or any work whose licence limits printing or exporting. Free to use and Open, with credit
// work has none.
func (l Licence) AICapped() bool { return l.describe().AICapped }

// AICap is the cap that holds: the percentage of the work, and the days it is counted over. The
// person may lower the percentage or lengthen the days at any time; a looser one holds only for
// their own work or with the rights holder's permission (AICapConfirmed). The percentage is never
// above the licence's own export percentage.
func (l Licence) AICap() (percent float64, days int) {
	d := l.describe()
	return d.CapPercent, d.CapDays
}

// WithAICap returns the licence with the person's cap (a zero value leaves that part as it is). A cap
// that sends no more than the one now holding can always be set. A looser one is accepted for the
// person's own work, or when they confirm permission from the rights holder; that is recorded with
// its date (today, as 2006-01-02).
func (l Licence) WithAICap(percent float64, days int, permission bool, today string) (Licence, error) {
	out, err := ask[Licence]("licence.with_ai_cap", map[string]any{"licence": l, "percent": percent, "days": days,
		"permission": permission, "today": today})
	if err != nil {
		return l, err
	}
	return out, nil
}

// FormatPercent writes a percentage without a trailing ".0".
func FormatPercent(p float64) string { return strconv.FormatFloat(p, 'f', -1, 64) }
