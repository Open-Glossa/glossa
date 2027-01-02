package csl

import (
	"bytes"
	"fmt"
)

// The styles and locales that ship with Glossa, and how a style is found by its id, are the Rust core's
// (core/src/csl/library.rs).

// bundledFile is a bundled style's or locale's text.
func bundledFile(name string) ([]byte, error) {
	var text *string
	if err := ask(map[string]any{"op": "bundled_file", "name": name}, &text); err != nil {
		return nil, err
	}
	if text == nil {
		return nil, fmt.Errorf("csl: no bundled file %q", name)
	}
	return []byte(*text), nil
}

// BundledStyle loads a bundled style by its short id.
func BundledStyle(id string) (*Style, error) {
	b, err := bundledFile(id + ".csl")
	if err != nil {
		return nil, err
	}
	return LoadStyle(bytes.NewReader(b))
}

// BundledLocales returns the locales that ship with Glossa (en-US and en-GB).
func BundledLocales() *Locales {
	set := NewLocales()
	for _, name := range []string{"locales-en-US.xml", "locales-en-GB.xml"} {
		b, err := bundledFile(name)
		if err != nil {
			continue
		}
		if l, err := LoadLocale(bytes.NewReader(b)); err == nil {
			set.Add(l)
		}
	}
	return set
}
