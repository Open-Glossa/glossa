package csl

// AskCite asks the Rust core's citing code (core/src/csl/cite) to do one thing and reads its answer
// into out. With a style, the request carries it and the locales it can use.
func AskCite(do string, style *Style, request map[string]any, out any) error {
	if request == nil {
		request = map[string]any{}
	}
	request["do"] = do
	if style != nil {
		request["style"] = style.xml
		if style.parent != "" {
			request["parent"] = style.parent
		}
		request["lang"] = style.DefaultLocale()
		request["locales"] = BundledLocales().wanted(style.DefaultLocale())
	}
	return ask(map[string]any{"op": "cite", "cite": request}, out)
}
