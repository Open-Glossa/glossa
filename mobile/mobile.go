// Package mobile is the Go core as a phone app sees it (ADR 0008): the native shell starts it once and
// passes the interface's Run(command, json) calls through. gomobile builds it, so the exported API uses
// only types gomobile can carry.
package mobile

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"os"
	"path/filepath"
	"runtime/debug"
	"strings"
	"sync"
	"time"

	"github.com/Perlsowisdom/glossa/internal/assistant"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/all"
	"github.com/Perlsowisdom/glossa/internal/store"
	foldersync "github.com/Perlsowisdom/glossa/internal/sync"
)

// Events carries what the core tells the interface; data is JSON.
type Events interface {
	Emit(name, data string)
}

// Core is the running core.
type Core struct {
	ctx  context.Context
	stop context.CancelFunc
	reg  *command.Registry
	env  *command.Env
	wg   sync.WaitGroup
	emit func(name string, data any)
	mu   sync.Mutex // one automatic sync at a time, and none once closing
}

// memoryLimit is lower than the desktop's, because a phone ends apps that grow large (ADR 0008).
const memoryLimit = 200 << 20

// Start opens the library in dataDir. cacheDir is where temporary files go. timeZone is the phone's zone name, such as "America/Chicago":
// Go on Android does not find it by itself. keys holds the keys and sign-ins of online services; without it they are
// forgotten when the app closes. events may be nil.
func Start(dataDir, cacheDir, timeZone string, keys Keys, events Events) (*Core, error) {
	debug.SetMemoryLimit(memoryLimit)
	if err := setFolders(dataDir, cacheDir); err != nil {
		return nil, err
	}
	if loc, err := time.LoadLocation(timeZone); err == nil && timeZone != "" {
		time.Local = loc
	}
	s, err := store.Open(filepath.Join(dataDir, "library.db"))
	if err != nil {
		return nil, err
	}
	reg, plugins, _ := all.RegistryFull(dataDir, secretStore(keys))
	emit := func(name string, data any) {
		if events == nil {
			return
		}
		b, err := json.Marshal(data)
		if err != nil {
			log.Printf("event %s: %v", name, err)
			return
		}
		events.Emit(name, string(b))
	}
	if plugins != nil {
		plugins.Emit = emit
		// A plugin's sign-in page opens in the phone's browser; the interface asks the shell to open it (mobile.ts).
		plugins.OpenBrowser = func(_ context.Context, url string) error {
			if events == nil {
				return errors.New("no screen is open to sign in from")
			}
			emit("browser:open", url)
			return nil
		}
	}
	ctx, stop := context.WithCancel(foldersync.WithEmitter(assistant.WithEmitter(context.Background(), emit), emit))
	c := &Core{ctx: ctx, stop: stop, reg: reg, env: &command.Env{Store: s}, emit: emit}
	// Books added before the app was last closed may still need indexing.
	c.wg.Add(1)
	go func() {
		defer c.wg.Done()
		if _, err := c.run("search.index", nil); err != nil && ctx.Err() == nil {
			log.Printf("search.index: %v", err)
		}
	}()
	// Sync, if the person set it up: at start and every few minutes, as on the desktop.
	c.wg.Add(1)
	go func() {
		defer c.wg.Done()
		tick := time.NewTicker(foldersync.AutoEvery)
		defer tick.Stop()
		for {
			c.Sync()
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
			}
		}
	}()
	return c, nil
}

// Sync syncs now if the person set sync up and left it automatic. The shell calls it when the app comes to the screen and
// when it leaves, because a phone stops the timers of an app that is out of sight. It takes as long as the sync does.
func (c *Core) Sync() {
	if !c.mu.TryLock() {
		return // one is running
	}
	defer c.mu.Unlock()
	if c.ctx.Err() != nil {
		return
	}
	res, err := c.run("sync.auto", nil)
	if err != nil {
		log.Printf("sync.auto: %v", err)
		return
	}
	r, ok := res.(foldersync.AutoResult)
	if !ok {
		return
	}
	c.emit("sync:done", r)
	if r.Ran && r.Result != nil && (r.Result.Pulled.Changes > 0 || r.Result.Blobs.Downloaded+r.Result.Blobs.Linked+r.Result.Blobs.Removed > 0) {
		c.emit("library:changed", nil)
		if _, err := c.run("search.index", nil); err != nil && c.ctx.Err() == nil {
			log.Printf("search.index: %v", err)
		}
	}
}

// setFolders tells Go where this app may write. The shell cannot: Go reads the environment the process started with,
// so it never sees what Java sets, and falls back to /data/local/tmp, which apps may not write to.
func setFolders(dataDir, cacheDir string) error {
	if err := os.Setenv("HOME", dataDir); err != nil {
		return err
	}
	return os.Setenv("TMPDIR", cacheDir)
}

// Commands describes every command, as a JSON list.
func (c *Core) Commands() (string, error) {
	b, err := json.Marshal(c.reg.List())
	return string(b), err
}

// Run runs a command with JSON parameters and returns its JSON result.
func (c *Core) Run(id, params string) (string, error) {
	res, err := c.run(id, json.RawMessage(params))
	if err != nil {
		return "", err
	}
	// As on the desktop: books that have just arrived become searchable now, not when the app next starts.
	if strings.HasPrefix(id, "library.add") || id == "library.scan" || id == "library.relocate_folder" {
		if _, err := c.run("search.index", nil); err != nil {
			log.Printf("search.index: %v", err)
		}
	}
	b, err := json.Marshal(res)
	return string(b), err
}

// run turns a panic into an error: in a phone app it would otherwise end the whole process.
func (c *Core) run(id string, params json.RawMessage) (res any, err error) {
	defer func() {
		if p := recover(); p != nil {
			log.Printf("command %s: %v\n%s", id, p, debug.Stack())
			err = fmt.Errorf("something went wrong in %s", id)
		}
	}()
	return c.reg.Run(c.ctx, c.env, id, params)
}

// Close ends background work and closes the library.
func (c *Core) Close() {
	c.stop()
	c.wg.Wait()
	c.mu.Lock() // a sync the shell asked for has ended
	defer c.mu.Unlock()
	if _, err := c.reg.Run(context.Background(), c.env, "search.cancel", nil); err != nil {
		log.Printf("search.cancel: %v", err)
	}
	c.reg.Close()
	if err := c.env.Store.Close(); err != nil {
		log.Printf("close library: %v", err)
	}
}
