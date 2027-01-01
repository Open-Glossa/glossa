package picture

import (
	"errors"

	"github.com/Perlsowisdom/glossa/internal/store"
)

// An SVG is a program as much as a picture: it can hold scripts, event handlers, links to other sites and
// references to other files. Glossa never keeps one as it came. The core (core/src/commands/picture/svg.rs) reads it as XML and writes a new
// one from an allow-list: only the drawing elements and presentation attributes below survive, and anything that
// could run code or reach outside the file is dropped. What is stored (and so hashed and synced) is the clean copy.
//
// Dropped for good: script, style (a style sheet can import and fetch), foreignObject, animation (set, animate
// ...: they can rewrite an attribute into a link), feImage, any element in another namespace (editor extras
// such as inkscape:), every on* attribute, every attribute not listed, comments, processing instructions and
// DOCTYPE. A link (href, xlink:href) is kept only as "#id" inside the file, or as an embedded raster picture
// (data:image/png, jpeg, gif or webp, base64). url(...) in a value is kept only as url(#id). A "javascript:" or
// "data:" anywhere else drops the attribute. <a> is unwrapped: its children stay, the link goes.

// sanitiseSVG returns a clean copy of an SVG, and its width and height (from the viewBox, else width and height).
func sanitiseSVG(data []byte) ([]byte, int, int, error) {
	got, err := store.Pure[struct {
		Data   []byte `json:"data"`
		Width  int    `json:"width"`
		Height int    `json:"height"`
	}]("picture.sanitise", map[string]any{"bytes": data})
	if err != nil {
		return nil, 0, 0, errors.New(err.Error())
	}
	return got.Data, got.Width, got.Height, nil
}
