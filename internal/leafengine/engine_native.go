//go:build !js

package leafengine

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"runtime/debug"

	"github.com/tetratelabs/wazero"
	"github.com/tetratelabs/wazero/api"
)

// Engine is a running copy of the engine. It is not for use by several goroutines at once.
type Engine struct {
	ctx   context.Context
	rt    wazero.Runtime
	cache wazero.CompilationCache
	mod   api.Module
}

// Open starts the engine. Close it when the files are read.
func Open(ctx context.Context) (*Engine, error) {
	wasm, err := program()
	if err != nil {
		return nil, err
	}
	e := &Engine{ctx: ctx}
	cfg := wazero.NewRuntimeConfig().WithMemoryLimitPages(maxPages)
	// Keeping the compiled program saves about a second on each later import. Without a cache directory, or on a
	// system where wazero interprets (Android), there is nothing to keep.
	if dir, err := os.UserCacheDir(); err == nil {
		if c, err := wazero.NewCompilationCacheWithDir(filepath.Join(dir, "glossa", "leaf-engine")); err == nil {
			e.cache, cfg = c, cfg.WithCompilationCache(c)
		}
	}
	e.rt = wazero.NewRuntimeWithConfig(ctx, cfg)
	if e.mod, err = e.rt.Instantiate(ctx, wasm); err != nil {
		e.Close()
		return nil, err
	}
	return e, nil
}

// Close stops the engine and gives its memory back to the system.
func (e *Engine) Close() {
	e.rt.Close(e.ctx)
	if e.cache != nil {
		e.cache.Close(e.ctx)
	}
	e.mod = nil
	debug.FreeOSMemory()
}

func (e *Engine) fn(name string, args ...uint64) (uint64, error) {
	f := e.mod.ExportedFunction(name)
	if f == nil {
		return 0, errors.New("the engine has no " + name)
	}
	res, err := f.Call(e.ctx, args...)
	if err != nil || len(res) == 0 {
		return 0, err
	}
	return res[0], nil
}

// call passes in to one of the engine's functions and returns a copy of what it answers.
func (e *Engine) call(name string, in []byte) ([]byte, error) {
	var ptr uint64
	if len(in) > 0 {
		var err error
		if ptr, err = e.fn("alloc", uint64(len(in))); err != nil {
			return nil, err
		}
		if !e.mod.Memory().Write(uint32(ptr), in) {
			return nil, errors.New("the file does not fit in the engine's memory")
		}
	}
	out, err := e.fn(name, ptr, uint64(len(in)))
	if err != nil {
		return nil, err
	}
	if len(in) > 0 {
		if _, err := e.fn("dealloc", ptr, uint64(len(in))); err != nil {
			return nil, err
		}
	}
	n, err := e.fn("last_result_len")
	if err != nil {
		return nil, err
	}
	view, ok := e.mod.Memory().Read(uint32(out), uint32(n))
	if !ok || out == 0 || n == 0 {
		return nil, errors.New("the engine gave no answer")
	}
	res := append([]byte(nil), view...)
	_, err = e.fn("dealloc", out, n)
	return res, err
}
