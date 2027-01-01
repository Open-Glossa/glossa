//go:build js || goindex

package search

import (
	"strings"
	"testing"
)

func TestPackText(t *testing.T) {
	long := strings.Repeat("The grace of the Lord Jesus Christ be with you all. ", 20)
	for _, s := range []string{"", "a", "Ἐν ἀρχῇ ἦν ὁ λόγος", long} {
		b := packText(s)
		got, err := unpackText(b)
		if err != nil || got != s {
			t.Fatalf("%.20q: got %.20q, %v", s, got, err)
		}
	}
	if b := packText(long); b[0] != flateV1 || len(b) > len(long)/4 {
		t.Errorf("long text packed to %d of %d bytes", len(b), len(long))
	}
	if b := packText("a"); b[0] != rawText {
		t.Errorf("short text should be stored as is: %v", b)
	}
	if _, err := unpackText([]byte{9, 1}); err == nil {
		t.Error("unknown blob kind accepted")
	}
	loc, text, err := unpackPassage(packPassage(`{"page":2}`, "line one\nline two"))
	if loc != `{"page":2}` || text != "line one\nline two" || err != nil {
		t.Errorf("passage: %q %q %v", loc, text, err)
	}
}
