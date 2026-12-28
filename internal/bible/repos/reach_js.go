//go:build js

package repos

// reachable says whether this build can download from a source. A web page may only read from a server that allows
// other sites to (CORS), and these did not, or could not be checked, when the web version was made (docs/web.md).
func reachable(id string) bool {
	switch id {
	case "crosswire", "ebible", "openbible", "fathers", "berean":
		return false
	}
	return true
}
