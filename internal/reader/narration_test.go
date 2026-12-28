package reader

import "testing"

// A narrated chapter's timings come out in reading order, naming the elements as the chapter's HTML does; clips that
// read another document, name no recording of the book or have a bad time are left out.
func TestNarrationClips(t *testing.T) {
	e := &epub{audio: map[string]string{"o/a/c.mp3": "audio/mpeg"}}
	smil := []byte(`<smil xmlns="http://www.w3.org/ns/SMIL"><body><seq>
<par><text src="../t/c.xhtml#s1"/><audio src="../a/c.mp3" clipBegin="0s" clipEnd="0:00:02.5"/></par>
<par><text src="../t/c.xhtml#s 2"/><audio src="../a/c.mp3" clipBegin="2500ms"/></par>
<par><text src="../t/other.xhtml#s3"/><audio src="../a/c.mp3"/></par>
<par><text src="../t/c.xhtml#s4"/><audio src="http://example.com/x.mp3"/></par>
<par><text src="../t/c.xhtml#s5"/><audio src="../a/c.mp3" clipBegin="soon"/></par>
</seq></body></smil>`)
	got := e.clips(smil, "O/m/c.smil", "O/t/c.xhtml")
	want := []NarrationClip{{ID: "bk-s1", Audio: "O/a/c.mp3", Begin: 0, End: 2.5}, {ID: "bk-s_2", Audio: "O/a/c.mp3", Begin: 2.5}}
	if len(got) != 2 || got[0] != want[0] || got[1] != want[1] {
		t.Errorf("clips %+v", got)
	}
}
