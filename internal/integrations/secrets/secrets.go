// Package secrets keeps API keys and tokens in the operating system keychain (Windows Credential
// Manager, macOS Keychain, Secret Service on Linux). Nothing here writes to a database or file.
// The keychain itself is reached by the Rust core (core/src/integrations/keychain.rs).
package secrets

import (
	"context"
	"errors"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/appdir"
	"github.com/Perlsowisdom/glossa/internal/integrations/rustcore"
)

// Service is the keychain service name all Glossa secrets are filed under. The interface tests
// set GLOSSA_KEYRING_SERVICE to file theirs under another name, apart from the person's own.
const Service = "glossa"

// ServiceEnv names the environment variable that overrides Service.
const ServiceEnv = "GLOSSA_KEYRING_SERVICE"

// ErrNotFound means no secret is stored under that name.
var ErrNotFound = errors.New("secrets: not found")

// Store is a keychain. Names are short identifiers such as "apibible.key".
type Store interface {
	Get(name string) (string, error)
	Set(name, value string) error
	Delete(name string) error
}

// osStore files secrets under service. A name that is not there is read from legacy, if set, and
// saved under service; Delete removes it from both.
type osStore struct {
	core            *rustcore.Core
	service, legacy string
}

// LegacyService is the service name Xegesis filed secrets under, before the rename.
const LegacyService = "xegesis"

// OS returns the operating system keychain.
func OS() Store {
	if s := appdir.Getenv(ServiceEnv); s != "" {
		return osStore{core: rustcore.New(), service: s}
	}
	return osStore{core: rustcore.New(), service: Service, legacy: LegacyService}
}

func (o osStore) call(op, name, value string, out any) error {
	return o.core.Call(context.Background(), map[string]any{"service": "keychain", "op": op,
		"keychain": o.service, "legacy": o.legacy, "name": name, "value": value}, out)
}

func (o osStore) Get(name string) (string, error) {
	var v *string
	if err := o.call("get", name, "", &v); err != nil {
		return "", err
	}
	if v == nil {
		return "", ErrNotFound
	}
	return *v, nil
}

func (o osStore) Set(name, value string) error { return o.call("set", name, value, nil) }

func (o osStore) Delete(name string) error { return o.call("delete", name, "", nil) }

// Memory is an in-memory Store for tests.
type Memory struct {
	mu sync.Mutex
	m  map[string]string
}

func NewMemory() *Memory { return &Memory{m: map[string]string{}} }

func (s *Memory) Get(name string) (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	v, ok := s.m[name]
	if !ok {
		return "", ErrNotFound
	}
	return v, nil
}

func (s *Memory) Set(name, value string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.m[name] = value
	return nil
}

func (s *Memory) Delete(name string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.m, name)
	return nil
}
