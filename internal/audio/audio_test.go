package audio

import (
	"fmt"
	"testing"
)

func TestLocate(t *testing.T) {
	for _, c := range []struct {
		ref  string
		step int
		want string
	}{
		{"John 3:16", 0, "JHN/3"},
		{"Gen 1", -1, "GEN/1"},
		{"Gen 50", 1, "EXO/1"},
		{"Exod 1", -1, "GEN/50"},
		{"Ps 150", 1, "PRO/1"},
		{"Joel 3", 1, "AMO/1"},
		{"Matt 1", -1, "MAL/4"},
		{"Rev 22", 1, "REV/22"},
	} {
		_, code, ch, err := locate(ChapterParams{Ref: c.ref, Step: c.step})
		if got := fmt.Sprintf("%s/%d", code, ch); err != nil || got != c.want {
			t.Errorf("%s %+d: %s %v", c.ref, c.step, got, err)
		}
	}
}
