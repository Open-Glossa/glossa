package plugin

import (
	"context"
	"os"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// migrateAudio turns the Audio Bibles plugin on, once, for a person who had turned recordings on while they were part
// of Glossa itself. That choice was a marker file beside the library.
func (m *Manager) migrateAudio(ctx context.Context, env *command.Env) error {
	marker := filepath.Join(filepath.Dir(m.dir), "audio-on")
	if _, err := os.Stat(marker); err != nil {
		return nil
	}
	if _, err := m.load("audio"); err != nil {
		return nil // removed on this device
	}
	if _, err := m.setEnabled(ctx, env, "audio", true); err != nil {
		return err
	}
	return os.Remove(marker)
}
