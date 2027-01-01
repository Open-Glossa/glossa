package plugin

import (
	"context"
	"encoding/json"
	"errors"
	"slices"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/lectionary"
)

// A plugin with the lectionary permission gives the appointed readings shown in reading plans, the Bible and sermons (ADR 0039). It registers
// one handler, lectionary(call).

// maxLectionaryReply is the most one answer may carry, in bytes.
const maxLectionaryReply = 1 << 20

// LectionaryProviders lists the plugins that give readings and are on now.
func (m *Manager) LectionaryProviders(ctx context.Context, env *command.Env) []lectionary.Provider {
	if env == nil || env.Store == nil {
		return nil
	}
	m.Prepare(ctx, env)
	if m.AllOff() {
		return nil
	}
	var out []lectionary.Provider
	for _, e := range m.installed() {
		if !e.State.Enabled || e.Manifest.Kind == KindTheme || e.Manifest.Kind == KindSync {
			continue
		}
		if slices.Contains(e.Manifest.Permissions, PermLectionary) && slices.Contains(e.grantedNow(), PermLectionary) {
			out = append(out, lectionarySource{m: m, id: e.Manifest.ID, name: e.Manifest.Name})
		}
	}
	return out
}

type lectionarySource struct {
	m        *Manager
	id, name string
}

func (s lectionarySource) ID() string   { return s.id }
func (s lectionarySource) Name() string { return s.name }

// Call asks the plugin one question.
func (s lectionarySource) Call(ctx context.Context, env *command.Env, call any) (json.RawMessage, error) {
	rt, err := s.m.runtime(env, s.id)
	if err != nil {
		return nil, err
	}
	if !rt.Has("lectionary") {
		return nil, errors.New(s.name + " does not answer questions about readings.")
	}
	raw, err := rt.Call(ctx, "lectionary", call)
	if err != nil {
		return nil, err
	}
	if len(raw) > maxLectionaryReply {
		return nil, errors.New(s.name + " sent more than OpenGlossa can take in one go.")
	}
	return raw, nil
}
