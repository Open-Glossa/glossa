package plugin

import (
	"context"
	"encoding/json"
	"errors"
	"slices"

	"github.com/Perlsowisdom/glossa/internal/audio"
	"github.com/Perlsowisdom/glossa/internal/command"
)

// A plugin with an audio:<host> permission adds recordings to the Bible audio player (ADR 0034). It registers one handler,
// audio(call). It never plays anything itself: it gives an address, and the player streams it.

// maxAudioReply is the most one answer may carry, in bytes.
const maxAudioReply = 1 << 20

// AudioProviders lists the plugins that offer recordings and are on now.
func (m *Manager) AudioProviders(ctx context.Context, env *command.Env) []audio.Provider {
	if env == nil || env.Store == nil {
		return nil
	}
	m.Prepare(ctx, env)
	if m.AllOff() {
		return nil
	}
	var out []audio.Provider
	for _, e := range m.installed() {
		if !e.State.Enabled || e.Manifest.Kind == KindTheme || e.Manifest.Kind == KindSync {
			continue
		}
		if hosts := audioHosts(e.Manifest.Permissions, e.grantedNow()); len(hosts) > 0 {
			out = append(out, audioSource{m: m, id: e.Manifest.ID, name: e.Manifest.Name, hosts: hosts})
		}
	}
	return out
}

// audioHosts are the hosts of the audio permissions that are both asked for and granted.
func audioHosts(asked, granted []string) []string {
	var out []string
	for _, s := range asked {
		if p, err := ParsePerm(s); err == nil && p.Kind == "audio" && slices.Contains(granted, s) {
			out = append(out, p.Host)
		}
	}
	return out
}

type audioSource struct {
	m        *Manager
	id, name string
	hosts    []string
}

func (s audioSource) ID() string      { return s.id }
func (s audioSource) Name() string    { return s.name }
func (s audioSource) Hosts() []string { return s.hosts }

// Call asks the plugin one question.
func (s audioSource) Call(ctx context.Context, env *command.Env, call any) (json.RawMessage, error) {
	rt, err := s.m.runtime(env, s.id)
	if err != nil {
		return nil, err
	}
	if !rt.Has("audio") {
		return nil, errors.New(s.name + " does not answer questions about recordings.")
	}
	raw, err := rt.Call(ctx, "audio", call)
	if err != nil {
		return nil, err
	}
	if len(raw) > maxAudioReply {
		return nil, errors.New(s.name + " sent more than OpenGlossa can take in one go.")
	}
	return raw, nil
}
