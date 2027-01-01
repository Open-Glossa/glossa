package licence

// Where a licence came from.
const (
	FromFile  = "file"    // the book or Bible's own details name it
	ByDefault = "default" // nothing was stated, so the item is a personal copy
	ByUser    = "user"    // the user chose it
)

// FromRights reads a rights statement, such as an EPUB's dc:rights or an OSIS <rights>, and returns
// the licence it names. ok is false when it names none.
func FromRights(rights string) (l Licence, ok bool) {
	found := answer[*Licence]("licence.from_rights", map[string]any{"text": rights})
	if found == nil {
		return Licence{}, false
	}
	return *found, true
}

// Default is the licence of an item that states none: a personal copy with the usual limits.
func Default() Licence { return answer[Licence]("licence.default", nil) }

// Detect returns the licence a rights statement names, or the default.
func Detect(rights string) Licence {
	return answer[Licence]("licence.detect", map[string]any{"text": rights})
}

// Plain names a licence by its kind (Kind): Free to use, Open, with credit, Free to read or
// Personal copy. Unknown licences behave as personal copies and are named so.
func (l Licence) Plain() string { return l.describe().Info.Name }
