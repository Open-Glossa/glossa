package picture

// Type is a kind of picture Glossa accepts.
type Type struct {
	Mime string
	Ext  string
}

var (
	typePNG  = Type{"image/png", "png"}
	typeJPEG = Type{"image/jpeg", "jpg"}
	typeGIF  = Type{"image/gif", "gif"}
	typeWebP = Type{"image/webp", "webp"}
	typeSVG  = Type{"image/svg+xml", "svg"}
)

// ExtFor is the file extension for a MIME type ("png"), or "" for one Glossa does not accept.
func ExtFor(mime string) string {
	for _, t := range []Type{typePNG, typeJPEG, typeGIF, typeWebP, typeSVG} {
		if t.Mime == mime {
			return t.Ext
		}
	}
	return ""
}

// stripJPEG removes the metadata segments of a JPEG (Exif, which can hold where a photo was taken, and XMP), keeping
// everything that draws the picture. A file it cannot walk is returned unchanged.
func stripJPEG(d []byte) []byte {
	got, err := ask[[]byte]("strip_jpeg", map[string]any{"bytes": d})
	if err != nil {
		return d
	}
	return got
}
