package plugin

// CheckWords says what is wrong with a piece of text a plugin wants Glossa to show, or "" when it is fine:
// not empty, short enough, and in plain words (no markup, no code names).
func CheckWords(what, text string, max int) string {
	r := coreCheck(coreRequest{Op: "words", What: what, Text: text, Max: max})
	if r.Failed {
		return r.problem()
	}
	return r.Error
}

// DescribePerms says each permission in plain words, in the order given. An unknown one is said plainly too.
func DescribePerms(list []string) []string {
	out := make([]string, 0, len(list))
	for _, s := range list {
		out = append(out, DescribePerm(s))
	}
	return out
}

// DescribePerm is one permission in plain words, as the install screen shows it.
func DescribePerm(s string) string {
	r := coreCheck(coreRequest{Op: "perm", Perm: s})
	if len(r.Lines) == 0 {
		return r.problem()
	}
	return r.Lines[0]
}

// Words for the plugin's state in lists.
const (
	StatusStopped = "Stopped: took too long"
)
