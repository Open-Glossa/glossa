package backup

import (
	"log/slog"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/store"
)

// Document bodies use any's canonical Markdown (docs.any.org/database/markdown-import-export):
// blocks are separated by one blank line, every further blank line is an empty paragraph, at the
// edges of the text every blank line is an empty paragraph, and one trailing newline is a
// terminator. A block here is a run of non-blank lines; Glossa keeps block structure inside the
// text, so ParseBlocks and RenderBlocks only carry the blank-line rules.

// EncodeBody turns a stored body into the contents of an exported .md file: the body followed by
// the terminating newline. DecodeBody is its exact inverse for every body.
func EncodeBody(body string) string {
	if body == "" {
		return ""
	}
	return body + "\n"
}

// DecodeBody removes the terminator that EncodeBody added.
func DecodeBody(file string) string {
	return strings.TrimSuffix(file, "\n")
}

// ParseBlocks reads canonical Markdown (without its terminator) into blocks. An empty paragraph is
// the empty string.
func ParseBlocks(md string) []string {
	blocks, err := store.Pure[[]string]("backup.parse_blocks", map[string]any{"text": md})
	if err != nil {
		slog.Warn("reading Markdown failed", "error", err)
	}
	return blocks
}

// RenderBlocks is the inverse of ParseBlocks.
func RenderBlocks(blocks []string) string {
	md, err := store.Pure[string]("backup.render_blocks", map[string]any{"blocks": blocks})
	if err != nil {
		slog.Warn("writing Markdown failed", "error", err)
	}
	return md
}
