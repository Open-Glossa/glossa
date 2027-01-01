//go:build !windows

package library

import (
	"os"
	"path/filepath"
)

// documentsDir is ~/Documents.
func documentsDir() string {
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "Documents")
}
