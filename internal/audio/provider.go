package audio

// Plugins with an audio:<host> permission give the player its recordings (ADR 0034). The core asks such a plugin two
// things, through its audio(call) handler: what it has ({"type":"sources"}) and where one chapter is
// ({"type":"chapter"}). The player only ever gets an https address on a host the plugin declared.

import (
	"context"
	"encoding/json"
	"fmt"
	"net/url"
	"slices"
	"strings"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// Provider is a plugin that offers recordings. The plugin host supplies them (see SetProviders).
type Provider interface {
	ID() string
	Name() string
	// Hosts are the hosts its recordings may come from, from its permissions: exact names, or "*.example.com" for any name under one.
	Hosts() []string
	// Call asks the plugin one question (see the audio handler in docs/glossa.d.ts) and returns its answer as JSON.
	Call(ctx context.Context, env *command.Env, call any) (json.RawMessage, error)
}

// Providers lists the providers that are on now.
type Providers func(ctx context.Context, env *command.Env) []Provider

var (
	provMu sync.Mutex
	provs  = map[*command.Registry]Providers{}
)

// SetProviders says where a registry's audio commands find the plugins that offer recordings.
func SetProviders(r *command.Registry, p Providers) {
	provMu.Lock()
	provs[r] = p
	provMu.Unlock()
	r.OnClose(func() {
		provMu.Lock()
		delete(provs, r)
		provMu.Unlock()
	})
}

func providers(ctx context.Context, env *command.Env, r *command.Registry) []Provider {
	provMu.Lock()
	p := provs[r]
	provMu.Unlock()
	if p == nil {
		return nil
	}
	return p(ctx, env)
}

// Limits on what one plugin may list.
const (
	maxSources  = 500
	maxSourceID = 100
	maxName     = 120
	maxCredit   = 600
)

// Source is one recording a plugin offers. Key is what audio.chapter takes as source: "plugin:id".
type Source struct {
	Key    string `json:"key"`
	Name   string `json:"name"`
	Plugin string `json:"plugin"`
}

type Sources struct {
	Sources  []Source `json:"sources"`
	Problems []string `json:"problems,omitempty" desc:"What a plugin said when it could not list its recordings"`
}

type sourcesCall struct {
	Type string `json:"type"`
}

type chapterCall struct {
	Type    string `json:"type"`
	Source  string `json:"source"`
	Book    string `json:"book"`
	Chapter int    `json:"chapter"`
}

func listSources(ctx context.Context, env *command.Env, r *command.Registry) Sources {
	out := Sources{Sources: []Source{}}
	for _, p := range providers(ctx, env, r) {
		raw, err := p.Call(ctx, env, sourcesCall{Type: "sources"})
		var reply struct {
			Sources []struct {
				ID   string `json:"id"`
				Name string `json:"name"`
			} `json:"sources"`
			Problem string `json:"problem"`
		}
		if err == nil {
			err = json.Unmarshal(raw, &reply)
		}
		if err != nil {
			out.Problems = append(out.Problems, p.Name()+": "+err.Error())
			continue
		}
		if reply.Problem != "" {
			out.Problems = append(out.Problems, p.Name()+": "+clip(reply.Problem, maxCredit))
		}
		for i, s := range reply.Sources {
			if i == maxSources {
				break
			}
			if s.ID == "" || len(s.ID) > maxSourceID || s.Name == "" {
				continue
			}
			out.Sources = append(out.Sources, Source{Key: p.ID() + ":" + s.ID, Name: clip(s.Name, maxName), Plugin: p.Name()})
		}
	}
	return out
}

// pluginChapter asks the plugin named in key for one chapter and checks the address it gives.
func pluginChapter(ctx context.Context, env *command.Env, r *command.Registry, key, book string, ch int) (address, credit string, err error) {
	id, source, _ := strings.Cut(key, ":")
	list := providers(ctx, env, r)
	i := slices.IndexFunc(list, func(p Provider) bool { return p.ID() == id })
	if i < 0 || source == "" {
		return "", "", command.Errorf("not_found", "that recording's plugin is not installed or is turned off")
	}
	p := list[i]
	raw, err := p.Call(ctx, env, chapterCall{Type: "chapter", Source: source, Book: book, Chapter: ch})
	if err != nil {
		return "", "", command.Errorf("failed", "%s: %v", p.Name(), err)
	}
	var reply struct {
		URL         string `json:"url"`
		Attribution string `json:"attribution"`
	}
	if err := json.Unmarshal(raw, &reply); err != nil || reply.URL == "" {
		return "", "", command.Errorf("not_found", "%s has no recording of this chapter", p.Name())
	}
	if err := checkAddress(reply.URL, p.Hosts()); err != nil {
		return "", "", command.Errorf("failed", "%s: %v", p.Name(), err)
	}
	return reply.URL, clip(reply.Attribution, maxCredit), nil
}

// checkAddress allows only https, with no user name or port, on a host the plugin declared.
func checkAddress(address string, hosts []string) error {
	u, err := url.Parse(address)
	if err != nil || u.Scheme != "https" || u.User != nil || u.Port() != "" {
		return fmt.Errorf("the recording's address is not a plain https address")
	}
	h := strings.ToLower(u.Hostname())
	for _, allowed := range hosts {
		if suffix, ok := strings.CutPrefix(allowed, "*"); ok && strings.HasSuffix(h, suffix) || h == allowed {
			return nil
		}
	}
	return fmt.Errorf("the recording is on %s, which the plugin did not say it would use", h)
}

func clip(s string, max int) string {
	s = strings.Join(strings.Fields(s), " ")
	if r := []rune(s); len(r) > max {
		return string(r[:max]) + "…"
	}
	return s
}
