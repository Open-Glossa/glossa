//go:build js

package assistant

import "os/exec"

// prepare does nothing: a browser cannot start programs.
func prepare(*exec.Cmd) {}
