// Command glossa-bridge is part of a trial (trial/rust-window), not of the app: it lets a Rust window use the
// commands that are still written in Go. One JSON request per line on stdin, one answer or event per line on stdout.
package main

import (
	"bufio"
	"context"
	"encoding/json"
	"log"
	"os"
	"path/filepath"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/assistant"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/all"
	"github.com/Perlsowisdom/glossa/internal/datadir"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/store"
)

func main() {
	lib := os.Getenv("GLOSSA_LIBRARY")
	if lib == "" {
		dir, err := datadir.Default()
		if err != nil {
			log.Fatal(err)
		}
		if dir, err = datadir.Current(dir); err != nil {
			log.Fatal(err)
		}
		lib = filepath.Join(dir, "library.db")
	}
	s, err := store.Open(lib)
	if err != nil {
		log.Fatal(err)
	}
	defer s.Close()
	reg, plugins, _ := all.RegistryFull(filepath.Dir(lib), secrets.OS())
	defer reg.Close()
	env := &command.Env{Store: s}

	var mu sync.Mutex
	out := json.NewEncoder(os.Stdout)
	send := func(v any) {
		mu.Lock()
		defer mu.Unlock()
		_ = out.Encode(v)
	}
	emit := func(name string, data any) { send(map[string]any{"event": name, "data": data}) }
	plugins.Emit = emit
	ctx := assistant.WithEmitter(context.Background(), emit)
	go func() { _, _ = reg.Run(ctx, env, "search.index", nil) }()

	in := bufio.NewScanner(os.Stdin)
	in.Buffer(make([]byte, 1<<20), 1<<26)
	var wg sync.WaitGroup
	for in.Scan() {
		var req struct {
			N      uint64 `json:"n"`
			ID     string `json:"id"`
			Params string `json:"params"`
		}
		if err := json.Unmarshal(in.Bytes(), &req); err != nil {
			log.Print(err)
			continue
		}
		wg.Add(1)
		go func() {
			defer wg.Done()
			var res any
			var err error
			if req.ID == "" {
				res = reg.List()
			} else {
				res, err = reg.Run(ctx, env, req.ID, json.RawMessage(req.Params))
			}
			if err == nil {
				var b []byte
				if b, err = json.Marshal(res); err == nil {
					send(map[string]any{"n": req.N, "ok": true, "text": string(b)})
					return
				}
			}
			send(map[string]any{"n": req.N, "ok": false, "text": err.Error()})
		}()
	}
	wg.Wait()
}
