package bible

import (
	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/bible/sword"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

// MappedLicence is a licence read from a catalogue or a module's own .conf. Clear is false when
// the words do not say plainly what is allowed; the user is then asked.
type MappedLicence struct {
	Licence licence.Licence `json:"licence"`
	Clear   bool            `json:"clear"`
	Rights  string          `json:"rights"` // what the source said, word for word
}

func MustLicence(t licence.Type, spdx string) licence.Licence {
	l, err := licence.Defaults(t, spdx)
	if err != nil {
		l, _ = licence.Defaults(licence.Unknown, "")
	}
	return l
}

// SwordLicence maps a module's DistributionLicense, using the values the CrossWire .conf
// documentation lists (core/src/bible/catalogue.rs).
func SwordLicence(c sword.Conf) MappedLicence {
	var m MappedLicence
	if err := biblecore.Call(map[string]any{"op": "sword_licence", "conf": c}, &m); err != nil {
		return MappedLicence{Licence: MustLicence(licence.Unknown, "")}
	}
	return m
}
