package repos

import (
	"strings"
	"testing"
)

func TestWordsOfJesusRunToTheClosingQuote(t *testing.T) {
	red := func(items []haoInline) string {
		var b strings.Builder
		for _, it := range finishRed(items) {
			if it.WordsOfJesus {
				b.WriteString("[" + it.Text + "]")
			} else {
				b.WriteString(it.Text)
			}
		}
		return b.String()
	}
	for _, c := range []struct {
		in   []haoInline
		want string
	}{
		{[]haoInline{{Text: "“You give them", WordsOfJesus: true}, {Text: " food.” They asked"}}, "[“You give them][ food.”] They asked"},
		{[]haoInline{{Text: "“Go", WordsOfJesus: true}, {LineBreak: true}, {Text: " and see,"}, {Text: " now.” He said"}}, "[“Go][ and see,][ now.”] He said"},
		{[]haoInline{{Text: "“Peace.”", WordsOfJesus: true}, {Text: " “Who?” they said."}}, "[“Peace.”] “Who?” they said."},
		{[]haoInline{{Text: "For God", WordsOfJesus: true}, {Text: " did not send him."}}, "[For God][ did not send him.]"},
	} {
		if got := red(c.in); got != c.want {
			t.Errorf("got %q, want %q", got, c.want)
		}
	}
}
