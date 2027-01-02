package audio

import (
	"encoding/json"
	"testing"
)

// A plugin's recording is streamed only from a host it declared, over https.
func TestCheckAddress(t *testing.T) {
	hosts := []string{"audio.example.com", "*.cdn.example.org"}
	for address, ok := range map[string]bool{
		"https://audio.example.com/a.mp3?sig=1": true,
		"https://x.cdn.example.org/a.mp3":       true,
		"https://cdn.example.org/a.mp3":         false,
		"https://evilcdn.example.org/a.mp3":     false,
		"http://audio.example.com/a.mp3":        false,
		"https://u@audio.example.com/a.mp3":     false,
		"https://audio.example.com.evil.net/a":  false,
		"file:///etc/passwd":                    false,
	} {
		reply, err := json.Marshal(map[string]string{"url": address})
		if err != nil {
			t.Fatal(err)
		}
		got, err := readRecording(reply, hosts)
		if err != nil || (got.Refused == "") != ok {
			t.Errorf("%s: %+v %v", address, got, err)
		}
	}
}
