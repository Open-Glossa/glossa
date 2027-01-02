package bible

import "testing"

func TestSearchBySpeaker(t *testing.T) {
	e := setup(t)
	e.installBoth()
	refs := func(p map[string]any) []string {
		var hits []Hit
		e.must("bible.search", p, &hits)
		out := []string{}
		for _, h := range hits {
			out = append(out, h.Ref)
		}
		return out
	}
	// John 3:16 may be Jesus or the writer, so it is found and marked.
	var hits []Hit
	e.must("bible.search", map[string]any{"query": "world", "speaker": "jesus", "modules": []string{"kjv"}}, &hits)
	if len(hits) == 0 || !hits[0].Maybe {
		t.Errorf("John 3:16 as Jesus = %+v", hits)
	}
	// Genesis 1:1 is the narrator's; nobody speaks it.
	if got := refs(map[string]any{"query": "beginning", "speaker": "God", "modules": []string{"kjv"}}); len(got) != 0 {
		t.Errorf("narration = %v", got)
	}
	// Without words: everything the person says, also in a Bible with another numbering.
	if got := refs(map[string]any{"speaker": "God", "modules": []string{"web"}, "ref": "Mal"}); len(got) == 0 {
		t.Error("God speaks in Malachi 4")
	}
	if err := e.run("bible.search", map[string]any{"speaker": "Pharaoh"}, nil); code(err) != "bad_params" {
		t.Errorf("two Pharaohs: %v", err)
	}
}
