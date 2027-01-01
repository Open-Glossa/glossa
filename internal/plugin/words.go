package plugin

import (
	"fmt"
	"regexp"
	"strings"
	"unicode/utf8"
)

// jargon is what the interface's own tests keep out of Glossa's words (command names, snake_case names,
// stray code values); plugin words get the same check.
var jargon = regexp.MustCompile(`[a-z]+_[a-z]+|\b[a-z]+\.[a-z_]+\(|\bundefined\b|\bnull\b|\bNaN\b|\[object|<[a-zA-Z/!]|&[a-z]+;`)

// CheckWords says what is wrong with a piece of text a plugin wants Glossa to show, or "" when it is fine:
// not empty, short enough, and in plain words (no markup, no code names).
func CheckWords(what, text string, max int) string {
	t := strings.TrimSpace(text)
	switch {
	case t == "":
		return what + " is empty."
	case utf8.RuneCountInString(t) > max:
		return fmt.Sprintf("%s is too long: %d characters, and %d is the most.", what, utf8.RuneCountInString(t), max)
	case jargon.MatchString(t):
		return what + " has code or markup in it. Use plain words."
	}
	return ""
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
	p, err := ParsePerm(s)
	if err != nil {
		return "Something OpenGlossa doesn't know (" + s + ")."
	}
	switch p.Kind {
	case PermItemsRead:
		return "Read your notes, sermons, documents and highlights, and your books' titles and authors."
	case PermItemsWrite:
		return "Read, add and edit your notes and sermons, but not delete them."
	case PermLinks:
		return "Remember what each note or book is linked to in the other app."
	case PermFolder:
		return "Read and write files in one folder you choose, but not delete or rename them."
	case PermFolderRead:
		return "Read files in one folder you choose."
	case PermBooksAdd:
		return "Add books to your library."
	case PermBooksFile:
		return "Read your book files and send them. OpenGlossa asks you before it sends a personal copy, and never sends one the licence says you can't keep."
	case PermTextRead:
		return "Read Bible and book text in your library, where the licence allows it."
	case PermFolderSync:
		return "Add, replace and delete OpenGlossa's encrypted sync files in one folder you choose. It can't read what is in them."
	case PermSecret:
		return "Save one key or password in your device's password store."
	case PermSettings:
		return "Save its own settings."
	case PermSync:
		return "Sync when you press Sync now, and when OpenGlossa opens."
	case PermCite:
		return "Offer sources for you to cite."
	case "audio":
		if rest, ok := strings.CutPrefix(p.Host, "*."); ok {
			return "Play recordings in the Bible audio player from any address under " + rest + "."
		}
		return "Play recordings in the Bible audio player from " + p.Host + "."
	case PermLectionary:
		return "Show appointed readings in your reading plans, the Bible and your sermons."
	case PermReading:
		return "See and set where you are in your books, and how long you read."
	case PermHighlightsEdit:
		return "Edit your highlights and move them to the bin."
	case PermAuthOAuth:
		return "Sign you in to one online account through your web browser. It never sees your password."
	case PermLoopbackAsk:
		return "Talk to one program on this device, at the address you type."
	case "net":
		return "Talk to " + p.Host + "."
	case "net:loopback":
		return fmt.Sprintf("Talk to a program on this device (port %d).", p.Port)
	}
	return s
}

// Words for the plugin's state in lists.
const (
	StatusStopped = "Stopped: took too long"
)
