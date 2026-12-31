package leafengine

import (
	"bytes"
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"testing"
)

func TestEngineIsTheModulesOwn(t *testing.T) {
	if runtime.GOOS == "js" {
		t.Skip("needs the go command")
	}
	dir, err := exec.Command("go", "list", "-m", "-f", "{{.Dir}}", "github.com/dpshde/interleaf/cli").Output()
	if err != nil {
		t.Fatal(err)
	}
	want, err := os.ReadFile(filepath.Join(string(bytes.TrimSpace(dir)), "leaf", "interleaf_wasm.wasm.gz"))
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(want, engineGz) {
		t.Fatal("the engine is not the one in the module go.mod names: run go generate ./internal/leafengine")
	}
}

func TestParse(t *testing.T) {
	e, err := Open(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	defer e.Close()
	src := "v11n eng\nby source:tester\ntitle \"T\"\n@ROM.8.1-2\n  note:\n    See [[ROM.5.16]].\n  xref <-> ISA.53.5 [by ai:model]\n"
	for range 2 { // one engine reads many files
		got, err := e.Parse(src)
		if err != nil {
			t.Fatal(err)
		}
		if got.Header.By == nil || *got.Header.By != "source:tester" || len(got.Artifacts) != 2 || len(got.Diagnostics) != 0 {
			t.Fatalf("%+v", got)
		}
		if n, x := got.Artifacts[0], got.Artifacts[1]; n.Text != "See [[ROM.5.16]]." || n.Ref != "ROM.8.1-2" || n.Proposed() ||
			x.To != "ISA.53.5" || !x.Bidirectional || !x.Proposed() {
			t.Errorf("%+v", got.Artifacts)
		}
	}
	if _, err := e.Parse(""); err != nil {
		t.Error(err)
	}
}
