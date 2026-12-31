// Command gobench runs the Go library and search commands the way glossa-rust's "run" does, for the
// Rust trial's comparison. "gen <dir> <books>" writes the synthetic library of docs/performance.md.
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/scaletest"
	"github.com/Perlsowisdom/glossa/internal/search"
	"github.com/Perlsowisdom/glossa/internal/store"
)

func must(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func main() {
	switch os.Args[1] {
	case "gen":
		n, err := strconv.Atoi(os.Args[3])
		must(err)
		st, err := scaletest.Generate(scaletest.Config{Dir: os.Args[2], Books: n, Seed: 12})
		must(err)
		out, _ := json.Marshal(st)
		fmt.Println(string(out))
	case "run":
		data := os.Args[2]
		st, err := store.Open(filepath.Join(data, "library.db"))
		must(err)
		reg := command.NewRegistry()
		library.Register(reg)
		search.Register(reg, data)
		env := &command.Env{Store: st}
		for i := 3; i+1 < len(os.Args); i += 2 {
			start := time.Now()
			res, err := reg.Run(context.Background(), env, os.Args[i], json.RawMessage(os.Args[i+1]))
			ms := float64(time.Since(start).Microseconds()) / 1000
			if err != nil {
				res = map[string]string{"error": err.Error()}
			}
			out, _ := json.Marshal(res)
			fmt.Printf("%s\t%.3f\t%s\n", os.Args[i], ms, out)
		}
		status, _ := os.ReadFile("/proc/self/status")
		for _, l := range strings.Split(string(status), "\n") {
			if strings.HasPrefix(l, "VmHWM") {
				fmt.Println("peak\t" + strings.Fields(l)[1])
			}
		}
	}
}
