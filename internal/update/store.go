//go:build store || js

// Package update is the direct download's own auto-update. The Microsoft Store build is built with
// the tag "store" and has no updater at all, nor has the web version (js): this file is all they contain,
// so no update code, command or setting exists in them (the Store, or the web server, does the updating).
package update

import "github.com/Perlsowisdom/glossa/internal/command"

// Available is false in the Store build.
const Available = false

// Register adds nothing in the Store build.
func Register(*command.Registry) {}
