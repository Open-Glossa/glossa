// Package annotations keeps the two parts of the Readium Annotations format that Go still needs: reading an EPUB
// CFI, for a saved place, and the id a highlight has in a file. The format itself is core/src/annotations.
package annotations

import (
	"crypto/sha256"
	"fmt"
)

// NewID makes the id an annotation gets for a Glossa highlight: a urn:uuid derived from the highlight's id, so
// exporting twice gives the same ids and a file written here is recognised when it comes back. The core's export
// makes the same one.
func NewID(highlightID string) string {
	h := sha256.Sum256([]byte("glossa-highlight:" + highlightID))
	h[6] = h[6]&0x0f | 0x50 // version 5 style
	h[8] = h[8]&0x3f | 0x80
	return fmt.Sprintf("urn:uuid:%x-%x-%x-%x-%x", h[0:4], h[4:6], h[6:8], h[8:10], h[10:16])
}
