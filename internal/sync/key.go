package sync

import (
	"crypto/rand"
	"strings"
)

// A generated sync key is what a person keeps to encrypt their synced copy: 25 characters in five groups, 125 random bits,
// in Crockford's base32, which has no I, L, O or U to mistake for another character. It goes where a password goes.
const keyAlphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"

// NewKey makes a sync key.
func NewKey() (string, error) {
	b := make([]byte, 25)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	for i := range b {
		b[i] = keyAlphabet[int(b[i])%len(keyAlphabet)]
	}
	return grouped(string(b)), nil
}

func grouped(s string) string {
	return s[:5] + "-" + s[5:10] + "-" + s[10:15] + "-" + s[15:20] + "-" + s[20:]
}

// canonicalKey reads a key as a person may type it (any case, with or without the dashes, O for 0, I or L for 1) and
// returns it as it was made. ok is false for anything that is not a key.
func canonicalKey(s string) (string, bool) {
	s = strings.NewReplacer("-", "", " ", "", "\n", "", "\t", "").Replace(strings.ToUpper(s))
	s = strings.NewReplacer("O", "0", "I", "1", "L", "1").Replace(s)
	if len(s) != 25 || strings.Trim(s, keyAlphabet) != "" {
		return "", false
	}
	return grouped(s), true
}
