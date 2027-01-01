// Package leafengine runs the Interleaf project's engine for ".leaf" files (github.com/dpshde/interleaf, MIT).
//
// The engine is the WebAssembly program the Interleaf Go module ships, unchanged. It is
// run here, not through the module's own wrapper, for two reasons: the wrapper keeps the engine and all the memory it
// grew to until the program exits, and in the web version it would run one WebAssembly interpreter inside another,
// which takes over a minute for a large commentary. Here the engine lives only while files are being read, and a
// browser runs it itself.
package leafengine

import (
	"bytes"
	"compress/gzip"
	_ "embed"
	"encoding/json"
	"fmt"
	"io"
)

// The engine, copied unchanged from the module version go.mod names. After changing that version, run go generate.
//
//go:generate sh -c "cat \"$(go list -m -f '{{.Dir}}' github.com/dpshde/interleaf/cli)/leaf/interleaf_wasm.wasm.gz\" > interleaf_wasm.wasm.gz"
//go:embed interleaf_wasm.wasm.gz
var engineGz []byte

// maxPages bounds what a hostile file can make the engine allocate: 512 MiB, as the module itself sets it.
const maxPages = 8192

func program() ([]byte, error) {
	r, err := gzip.NewReader(bytes.NewReader(engineGz))
	if err != nil {
		return nil, err
	}
	defer r.Close()
	return io.ReadAll(r)
}

// Parse reads the text of one .leaf file. What is wrong with the file is in the document's diagnostics; an error means
// the engine itself could not run.
func (e *Engine) Parse(source string) (*Document, error) {
	out, err := e.call("wasm_parse_document", []byte(source))
	if err != nil {
		return nil, fmt.Errorf("leaf engine: %w", err)
	}
	doc := &Document{}
	if err := json.Unmarshal(out, doc); err != nil {
		return nil, fmt.Errorf("leaf engine: %w", err)
	}
	return doc, nil
}
