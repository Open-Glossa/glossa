package plugin

import (
	"context"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/audio"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

// fakeBibleBrain answers the three requests the plugin makes, in the shapes of Bible Brain's API.
func fakeBibleBrain(t *testing.T) *httptest.Server {
	s := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("key") != "k1" || r.URL.Query().Has("key") {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		switch r.URL.Path {
		case "/api/bibles":
			w.Write([]byte(`{"data":[{"abbr":"ENGXYZ","name":"Test Bible","filesets":{"dbp-prod":[
				{"id":"ENGXYZN2DA","type":"audio_drama","size":"NT"},{"id":"ENGXYZN2DA-opus16","type":"audio","size":"NT"},
				{"id":"ENGXYZ","type":"text_plain","size":"C"}]}}],"meta":{"pagination":{"total_pages":1}}}`))
		case "/api/bibles/filesets/ENGXYZN2DA/JHN/3":
			w.Write([]byte(`{"data":[{"path":"https://abc.cloudfront.net/JHN_3.mp3?sig=1"}]}`))
		case "/api/bibles/ENGXYZ/copyright":
			w.Write([]byte(`[{"id":"ENGXYZN2DA","copyright":{"copyright":"(c) 2000 Owner","organizations":[{"slug":"owner"}]}}]`))
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(s.Close)
	return s
}

// The shipped Audio Bibles plugin through the audio commands, Bible Brain being a fake server. A person who had
// recordings on before it was a plugin finds it on.
func TestAudioBiblesPlugin(t *testing.T) {
	fake := fakeBibleBrain(t)
	ctx := context.Background()
	reg := command.NewRegistry()
	core.Register(reg)
	audio.Register(reg)
	env := &command.Env{Store: openStore(t)}
	data := t.TempDir()
	marker := filepath.Join(data, "audio-on")
	if err := os.WriteFile(marker, nil, 0o644); err != nil {
		t.Fatal(err)
	}
	m := NewManager(filepath.Join(data, "plugins"), secrets.NewMemory(), reg, BuiltIn())
	audio.SetProviders(reg, m.AudioProviders)
	m.Net = NetConfig{Rate: 1000, Burst: 1000, HostMap: map[string]string{"4.dbt.io": fake.Listener.Addr().String()}}
	t.Cleanup(m.Close)
	run := func(id, params string) any {
		t.Helper()
		v, err := reg.Run(ctx, env, id, []byte(params))
		if err != nil {
			t.Fatal(id, err)
		}
		return v
	}

	s := run("audio.sources", `{}`).(audio.Sources)
	if len(s.Sources) != 3 || s.Sources[0].Key != "audio:bsb/souer" || len(s.Problems) != 0 {
		t.Fatalf("without a key: %+v", s)
	}
	if _, err := os.Stat(marker); !os.IsNotExist(err) {
		t.Error("the old marker is still there")
	}
	c := run("audio.chapter", `{"ref":"John 3","source":"audio:bsb/hays"}`).(audio.Chapter)
	if c.URL != "https://audio.bible.helloao.org/api/BSB/JHN/3/audio/hays.mp3" {
		t.Fatalf("BSB: %+v", c)
	}
	if _, err := m.setSecret(ctx, env, SecretParams{ID: "audio", Value: "wrong"}); err != nil {
		t.Fatal(err)
	}
	s = run("audio.sources", `{}`).(audio.Sources)
	if len(s.Sources) != 3 || len(s.Problems) != 1 || !strings.Contains(s.Problems[0], "refused the key") {
		t.Fatalf("a refused key: %+v", s)
	}
	if _, err := m.setSecret(ctx, env, SecretParams{ID: "audio", Value: "k1"}); err != nil {
		t.Fatal(err)
	}
	s = run("audio.sources", `{}`).(audio.Sources)
	if len(s.Sources) != 4 || s.Sources[3].Key != "audio:bb/ENGXYZ/ENGXYZN2DA" {
		t.Fatalf("with a key: %+v", s)
	}
	c = run("audio.chapter", `{"ref":"John 3","source":"audio:bb/ENGXYZ/ENGXYZN2DA"}`).(audio.Chapter)
	if c.URL != "https://abc.cloudfront.net/JHN_3.mp3?sig=1" || !strings.Contains(c.Attribution, "(c) 2000 Owner") {
		t.Fatalf("Bible Brain: %+v", c)
	}
	if _, err := m.disable(ctx, env, IDParams{ID: "audio"}); err != nil {
		t.Fatal(err)
	}
	if run("audio.available", `{}`).(audio.Available).On {
		t.Error("turned off, it is still offered")
	}
}
