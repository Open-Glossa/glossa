package repos

import (
	"testing"

	"go.uber.org/goleak"

	"github.com/Perlsowisdom/glossa/internal/bible"
)

// bible.words reads the word data's chapters into the installed BSB, and leaves it alone when one is missing.
func TestWords(t *testing.T) {
	before := goleak.IgnoreCurrent()
	t.Cleanup(func() { // after setup's own cleanup has closed the library
		goleak.VerifyNone(t, before, goleak.IgnoreTopFunction("net/http.(*persistConn).readLoop"),
			goleak.IgnoreTopFunction("net/http.(*persistConn).writeLoop"), goleak.IgnoreTopFunction("internal/poll.runtime_pollWait"))
	})
	e := setup(t)
	e.enable()
	e.f.files["/helloao/api/available_translations.json"] = []byte(`{"translations":[{"id":"BSB","englishName":"Berean Standard Bible",
		"language":"eng","license":{"publicDomain":true},"numberOfBooks":1,"totalNumberOfChapters":1,"totalNumberOfVerses":1,
		"availableFormats":["json"],"completeTranslationApiLink":"/api/BSB/complete.json"}]}`)
	e.f.files["/helloao/api/BSB/complete.json"] = []byte(`{"books":[{"id":"JHN","chapters":[{"chapter":{"number":1,
		"content":[{"type":"verse","number":1,"content":["In the beginning was the Word."]}]}}]}]}`)
	e.f.files["/helloao/api/d/bsb-interlinear/books.json"] = []byte(`{"books":[{"id":"JHN","order":43,"numberOfChapters":1}]}`)
	e.must("bible.sources", map[string]any{"refresh": true, "source": "helloao"}, nil)
	e.must("bible.get", map[string]any{"source": "helloao", "item": "BSB", "accept_licence": true}, nil)

	if err := e.run("bible.words", map[string]any{"module": "bsb"}, nil); code(err) != "failed" {
		t.Fatalf("a missing chapter: %v", err)
	}
	e.f.files["/helloao/api/d/bsb-interlinear/JHN/1.json"] = []byte(`{"chapter":{"content":[{"verse":1,"words":[
		{"pos":5,"bsbPos":1,"text":"Λόγος","strongs":"G3056","gloss":"Word"}]}]}}`)
	var m bible.Meta
	e.must("bible.words", map[string]any{"module": "bsb"}, &m)
	if !m.Tagged {
		t.Fatalf("not tagged: %+v", m)
	}
}
