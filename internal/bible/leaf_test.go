package bible

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/leafengine"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

func TestInstallLeaf(t *testing.T) {
	dir := t.TempDir()
	write := func(name, text string) {
		if err := os.WriteFile(filepath.Join(dir, name), []byte(text), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	head := "# License: CC BY-SA 4.0 (https://creativecommons.org/licenses/by-sa/4.0/)\nv11n eng\nby source:tester\n"
	write("ROM.leaf", head+`title "Notes — Romans"
@ROM.8
  note:
    The whole chapter.
@ROM.8.1-2
  mark gold
  note: [by source:ann-lee]
    First line,
    same paragraph, see [[ROM.5.16]].

    - an outline point
  note: [via ai:model]
    Guessed.
  xref <-> ISA.53.5, PSA.1.1-3 [rel see]
  xref -> ROM.1.1 [by ai:model]
chain "Thread"
  GEN.3.15 -> ROM.8.3
`)
	write("JHN.leaf", head+"title \"Notes — John\"\n@JHN.3.16\n  note:\n    Loved.\n")

	c := cmds{NewLibrary(t.TempDir())}
	defer c.l.Close()
	ctx := context.Background()
	res, err := c.install(ctx, nil, InstallParams{Path: dir})
	if err != nil {
		t.Fatal(err)
	}
	if len(res.Modules) != 2 || res.Modules[0].ID != "notes" || res.Modules[1].ID != "notes-xrefs" {
		t.Fatalf("modules %+v", res.Modules)
	}
	if l := res.Module.Licence; l.SPDX != "CC-BY-SA-4.0" || l.Origin != licence.FromFile {
		t.Errorf("licence %+v", l)
	}
	if got := strings.Join(res.Warnings, "; "); got != "Left out 1 highlights; Left out 1 chains of passages; "+
		"Left out 1 cross-references made by AI or a tool and not checked by a person" {
		t.Errorf("warnings %q", got)
	}

	got, err := c.forPassage(ctx, nil, ForPassageParams{Ref: "Rom 8:2"})
	if err != nil {
		t.Fatal(err)
	}
	if len(got.Commentaries) != 1 || len(got.Commentaries[0].Entries) != 1 {
		t.Fatalf("commentaries %+v", got.Commentaries)
	}
	m := got.Commentaries[0].Entries[0].Markup
	for _, want := range []string{"The whole chapter.", `Ann Lee:<p/>First line, same paragraph, see <r o="Rom.5.16">Romans 5:16</r>.<p/>- an outline point`,
		"Not checked by a person (added by model):<p/>Guessed."} {
		if !strings.Contains(m, want) {
			t.Errorf("markup lacks %q:\n%s", want, m)
		}
	}
	var to []string
	for _, x := range got.CrossRefs {
		to = append(to, x.ToRef)
	}
	if strings.Join(to, "; ") != "Isaiah 53:5; Psalms 1:1-3" {
		t.Errorf("cross-references %v", to)
	}
	back, err := c.forPassage(ctx, nil, ForPassageParams{Ref: "Isa 53:5"})
	if err != nil || len(back.CrossRefs) != 1 || back.CrossRefs[0].ToRef != "Romans 8:1-2" {
		t.Errorf("reverse %+v %v", back.CrossRefs, err)
	}

	if _, err := c.install(ctx, nil, InstallParams{Path: dir}); err == nil {
		t.Error("installed twice without replace")
	}
	engine, err := leafengine.Open(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer engine.Close()
	if _, err := parseLeaf(engine, "v11n lxx\nby source:tester\n"); err == nil {
		t.Error("another verse numbering was accepted")
	}
	f, err := parseLeaf(engine, "\ufeffv11n eng\r\nby source:tester\r\n@ROM.1.1\r\n  note:\r\n    Yes.\r\n")
	if err != nil || len(f.notes) != 1 || f.left[leftOther] != 0 {
		t.Errorf("Windows file: %+v %v", f, err)
	}
	write("bad.leaf", "@ROM.1.1\n  note:\n    Whose?\n")
	if _, err := c.install(ctx, nil, InstallParams{Path: filepath.Join(dir, "bad.leaf")}); err == nil {
		t.Error("a file with no by line was installed")
	}
}

func TestParseLeafRef(t *testing.T) {
	for in, want := range map[string]string{
		"ROM": "Romans 1-16", "PSA.51": "Psalms 51", "ROM.5-8": "Romans 5-8", "ROM.8.1-4": "Romans 8:1-4",
		"ISA.52.13-53.12": "Isaiah 52:13-53:12", "WIS.2.23": "Wisdom of Solomon 2:23", "Rom 8:15": "Romans 8:15", "XYZ.1": "",
	} {
		got := ""
		if r, ok := parseLeafRef(in); ok {
			got = r.String()
		}
		if got != want {
			t.Errorf("%s: %q, want %q", in, got, want)
		}
	}
}
