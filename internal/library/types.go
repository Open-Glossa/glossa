package library

// What books are is worked out by the Rust core (core/src/commands/library/classify.rs); these are the
// names it uses.

// The book types, in plain words. They are stored as written.
const (
	TypeBible       = "Bible"
	TypeCommentaryO = "Commentary (Old Testament)"
	TypeCommentaryN = "Commentary (New Testament)"
	TypeCommentaryW = "Commentary (whole Bible)"
	TypeDictionary  = "Dictionary or encyclopedia"
	TypeLexicon     = "Lexicon or grammar"
	TypeTheology    = "Theology"
	TypeHistory     = "Church history"
	TypeDevotional  = "Devotional"
	TypeSermons     = "Sermons"
	TypeBiography   = "Biography"
	TypeMonograph   = "Monograph (other)"
	TypeFiction     = "Fiction"
	TypeOther       = "Other"
)

// BookTypes lists the types a book can have. Monograph and Other are never guessed; they are for
// the user to choose.
var BookTypes = []string{TypeBible, TypeCommentaryO, TypeCommentaryN, TypeCommentaryW, TypeDictionary,
	TypeLexicon, TypeTheology, TypeHistory, TypeDevotional, TypeSermons, TypeBiography, TypeMonograph,
	TypeFiction, TypeOther}

// DefaultTraditions is the starting list of traditions. The user can add and remove names.
var DefaultTraditions = []string{"Anglican", "Baptist", "Catholic", "Eastern Orthodox", "Evangelical",
	"Jewish", "Lutheran", "Methodist", "Pentecostal", "Presbyterian", "Reformed"}
