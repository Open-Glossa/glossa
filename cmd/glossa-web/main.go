//go:build js

// Command glossa-web is the Go core as the web page sees it: a WebAssembly program that runs in a web worker
// (frontend/src/web/worker.ts) and passes the interface's commands through, as package mobile does for a phone.
package main

import (
	"syscall/js"
	_ "time/tzdata" // a browser has no zone files

	"github.com/Perlsowisdom/glossa/mobile"
)

// events sends what the core tells the interface to the worker.
type events struct{}

func (events) Emit(name, data string) { js.Global().Call("glossaEmit", name, data) }

func main() {
	// The worker sets these: where the library is kept and the person's time zone.
	config := js.Global().Get("glossaConfig")
	core, err := mobile.Start(config.Get("dataDir").String(), config.Get("tempDir").String(), config.Get("timeZone").String(), nil, events{})
	if err != nil {
		js.Global().Call("glossaStarted", err.Error())
		return
	}
	js.Global().Set("glossaRun", js.FuncOf(func(_ js.Value, args []js.Value) any {
		n, id, params := args[0].Int(), args[1].String(), args[2].String()
		// A command may wait for the network or the disk, which must not happen inside a call from JavaScript.
		go func() {
			var out string
			var err error
			if id == "" {
				out, err = core.Commands()
			} else {
				out, err = core.Run(id, params)
			}
			if err != nil {
				js.Global().Call("glossaDone", n, false, err.Error())
				return
			}
			js.Global().Call("glossaDone", n, true, out)
		}()
		return nil
	}))
	js.Global().Call("glossaStarted", "")
	select {}
}
