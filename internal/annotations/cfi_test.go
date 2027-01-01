package annotations

import "testing"

func TestACFIRangeIsRead(t *testing.T) {
	r, err := ParseCFI("epubcfi(/6/4!/4/10,/2/1:1,/3:4)")
	if err != nil {
		t.Fatal(err)
	}
	if r.Spine != 2 || len(r.Start.Steps) != 4 || r.Start.Offset != 1 || r.End.Steps[2].N != 3 || r.End.Offset != 4 {
		t.Fatalf("range %+v", r)
	}
	for _, bad := range []string{"", "/4,/2", "/x", "/4/2,:1"} {
		if _, err := ParseCFI(bad); err == nil {
			t.Errorf("%q should not read", bad)
		}
	}
}
