//go:build !js

package repos

// reachable says whether this build can download from a source.
func reachable(string) bool { return true }
