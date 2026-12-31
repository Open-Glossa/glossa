// Command sidecar is the whole Go core behind a small local HTTP door, so that the Rust trial can
// hand it every command it has not ported. For the trial only.
package main

import (
	"io"
	"log"
	"net/http"
	"os"
	"strings"

	"github.com/Perlsowisdom/glossa/mobile"
)

type events struct{}

func (events) Emit(string, string) {}

func main() {
	data, addr := os.Args[1], os.Args[2]
	core, err := mobile.Start(data, os.TempDir(), "UTC", nil, events{})
	if err != nil {
		log.Fatal(err)
	}
	reply := func(w http.ResponseWriter, out string, err error) {
		if err != nil {
			w.WriteHeader(http.StatusBadRequest)
			out = err.Error()
		}
		io.WriteString(w, out)
	}
	http.HandleFunc("/commands", func(w http.ResponseWriter, _ *http.Request) {
		out, err := core.Commands()
		reply(w, out, err)
	})
	http.HandleFunc("/run/", func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		out, err := core.Run(strings.TrimPrefix(r.URL.Path, "/run/"), string(body))
		reply(w, out, err)
	})
	log.Fatal(http.ListenAndServe(addr, nil))
}
