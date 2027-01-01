package logosimport

import "github.com/Perlsowisdom/glossa/internal/corecmd"

// Read maps everything in the snapshot to what Glossa keeps. It writes nothing. The core reads the
// copied files (core/src/logos).
func (s *Snapshot) Read() (*Result, error) {
	res := &Result{}
	if err := corecmd.Pure("core.logos.read", map[string]any{"files": s.have}, res); err != nil {
		return nil, err
	}
	return res, nil
}
