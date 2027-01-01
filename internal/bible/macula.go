package bible

import (
	"context"
	"io"
)

// MACULA Greek and MACULA Hebrew (Clear Bible, github.com/Clear-Bible/macula-greek and macula-hebrew) give a word-level table
// for the SBL Greek New Testament, the Nestle 1904 text and the Westminster Leningrad Codex. Each row is one word (Greek) or
// one morpheme (Hebrew; the rows of one word share the reference "GEN 1:1!3"). Only columns whose licence is clear are read:
//
//	Greek:  ref, text, after, lemma, strong, morph, gloss (the Berean Interlinear's gloss, public domain since 2023), english
//	        (Cherith glosses, CC BY 4.0).
//	Hebrew: ref, text, transliteration, after, strongnumberx, lemma, morph, lang, english (Cherith glosses, CC BY 4.0), gloss.
//
// Never read: the semantic domains and word senses used "with permission" (ln, domain, lexdomain, contextualdomain, coredomain,
// sdbh, extends), the Greek Septuagint equivalents (greek, greekstrong), the Mandarin glosses, frames and participant referents.

// MaculaVersion is the Version a MACULA module is installed with. Its words carry the same attributes as the STEPBible ones
// (s, m, g, t, l and, for a Hebrew word with prefixes or suffixes, u and p), so the interlinear draws it unchanged.
const MaculaVersion = "macula-1"

// InstallMacula makes one Bible module from a MACULA table (Greek: one file for the SBLGNT or the Nestle 1904 text; Hebrew:
// the Westminster Leningrad Codex), read in order. The Rust core reads the files (core/src/bible/tables.rs).
func (l *Library) InstallMacula(ctx context.Context, o InstallOptions, hebrew bool, files []io.Reader) (Meta, []string, error) {
	o.Version = MaculaVersion
	data, sizes, err := readFiles(files)
	if err != nil {
		return Meta{}, nil, err
	}
	return l.finishCore(ctx, o, map[string]any{"op": "macula", "sizes": sizes, "hebrew": hebrew}, data)
}
