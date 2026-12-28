package plugin

import "testing"

// The audio permission: the hosts a plugin may stream from are those it both asks for and was granted.
func TestAudioHosts(t *testing.T) {
	for s, ok := range map[string]bool{
		"audio:audio.example.com": true, "audio:*.example.com": true,
		"audio:*": false, "audio:*.com": false, "audio:https://example.com": false, "audio:1.2.3.4": false, "audio": false,
	} {
		if _, err := ParsePerm(s); (err == nil) != ok {
			t.Errorf("%s: %v", s, err)
		}
	}
	got := audioHosts([]string{"audio:a.example.com", "audio:b.example.com", "net:c.example.com"}, []string{"audio:a.example.com", "net:c.example.com"})
	if len(got) != 1 || got[0] != "a.example.com" {
		t.Error(got)
	}
}
