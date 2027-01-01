package repos

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

// The Free Use Bible API (bible.helloao.org, run by AO Lab; the API's code is MIT) serves each
// translation as JSON. Glossa reads available_translations.json for the list and downloads one
// translation's complete.json to install it, converting it to USFM for the usual importer.
// Each translation keeps its own licence; only Public Domain and Creative Commons ones are offered.

const helloaoName = "Free Use Bible API"

func (s *Service) helloaoSource() Source {
	return Source{ID: "helloao", Name: helloaoName, Kind: KindHelloAO, URL: s.helloao}
}

func helloaoComplete(it Item) string { return joinURL(it.base, it.ID, "complete.json") }

// isHelloAO reports whether url is on the Free Use Bible API, the only source Glossa retries.
func (s *Service) isHelloAO(url string) bool {
	return s.helloao != "" && strings.HasPrefix(url, strings.TrimRight(s.helloao, "/")+"/")
}

// withRetry runs f, and for the Free Use Bible API runs it again after each of the service's
// delays when it failed for a reason a later try could cure (a network error, a short body, 429 or
// a 5xx status).
func (s *Service) withRetry(ctx context.Context, url string, f func() error) error {
	if !s.isHelloAO(url) {
		return f()
	}
	for i := 0; ; i++ {
		err := f()
		if err == nil || ctx.Err() != nil || !retryable(err) || i >= len(s.delays) {
			return err
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(s.delays[i]):
		}
	}
}

func retryable(err error) bool {
	var st *statusError
	var big *tooLarge
	switch {
	case errors.Is(err, errNotFound), errors.As(err, &big), errors.Is(err, context.Canceled):
		return false
	case errors.As(err, &st):
		return st.code == 429 || st.code >= 500
	}
	return true
}

// helloaoTranslation is one entry of available_translations.json.
type helloaoTranslation struct {
	ID                  string        `json:"id"`
	Name                string        `json:"name"`
	EnglishName         string        `json:"englishName"`
	Website             string        `json:"website"`
	LicenseURL          string        `json:"licenseUrl"`
	LicenseNotice       string        `json:"licenseNotice"`
	LicenseNotes        string        `json:"licenseNotes"`
	ShortName           string        `json:"shortName"`
	Language            string        `json:"language"`
	LanguageEnglishName string        `json:"languageEnglishName"`
	AvailableFormats    []string      `json:"availableFormats"`
	CompleteLink        string        `json:"completeTranslationApiLink"`
	NumberOfBooks       int           `json:"numberOfBooks"`
	TotalChapters       int           `json:"totalNumberOfChapters"`
	TotalVerses         int           `json:"totalNumberOfVerses"`
	License             *helloaoTerms `json:"license"`
}

// helloaoTerms is the API's structured summary of a licence, set when it could be detected.
type helloaoTerms struct {
	Attribution   string `json:"attribution"`
	CommercialUse string `json:"commercialUse"`
	Derivatives   string `json:"derivatives"`
	Copyleft      bool   `json:"copyleft"`
	PublicDomain  bool   `json:"publicDomain"`
}

// parseHelloAO reads available_translations.json. A translation whose licence cannot be matched
// to Public Domain or a Creative Commons licence is left out of the list.
func parseHelloAO(src Source, data []byte) ([]Item, error) {
	var list struct {
		Translations []helloaoTranslation `json:"translations"`
	}
	if err := json.Unmarshal(data, &list); err != nil {
		return nil, err
	}
	if list.Translations == nil {
		return nil, errors.New("available_translations.json has no translations")
	}
	var out []Item
	for _, t := range list.Translations {
		if it, ok := helloaoItem(src, t); ok {
			out = append(out, it)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out, nil
}

func helloaoItem(src Source, t helloaoTranslation) (Item, bool) {
	if !validItemID(t.ID) {
		return Item{}, false
	}
	lic, ok := helloaoLicence(t)
	if !ok {
		return Item{}, false
	}
	name := firstNonEmpty(t.EnglishName, t.Name, t.ID)
	it := Item{Source: src.ID, SourceName: src.Name, ID: t.ID, Name: name,
		Abbreviation: abbreviation(t.ShortName, t.ID), Kind: "bible",
		Licence: lic.Licence, LicenceClear: lic.Clear, Rights: lic.Rights,
		About:  fmt.Sprintf("%d books, %d chapters, %d verses. Source: %s, %s", t.NumberOfBooks, t.TotalChapters, t.TotalVerses, src.Name, "https://bible.helloao.org/"),
		Origin: strings.TrimRight(src.URL, "/") + "/" + t.ID + "/", base: src.URL, kind: KindHelloAO}
	it.Language, it.LanguageName = lang(t.Language, t.LanguageEnglishName)
	switch {
	case t.NumberOfBooks == 0 || t.TotalVerses == 0:
		it.Reason = helloaoName + " lists no text for it"
	case len(t.AvailableFormats) > 0 && !slices.Contains(t.AvailableFormats, "json"):
		it.Reason = helloaoName + " does not offer it as JSON"
	case t.CompleteLink == "":
		it.Reason = helloaoName + " offers no complete download of it"
	default:
		it.Supported = true
	}
	return it, true
}

// helloaoLicence maps a translation's licence. Public Domain comes from the API's own publicDomain
// flag; a Creative Commons licence from a creativecommons.org link or a plain "CC BY-SA 4.0" in the
// licence URL or notice, then handled as eBible.org's are: by the licence package's defaults, so
// NC and ND terms are recorded in the licence's SPDX identifier and limits. The API's structured
// summary must not contradict the licence found (it must not forbid commercial use or derivatives
// where the licence found allows them). Anything else cannot be mapped and is not offered.
func helloaoLicence(t helloaoTranslation) (mapped, bool) {
	m := mapped{Clear: true, Rights: helloaoRights(t)}
	var l licence.Licence
	switch {
	case t.License != nil && t.License.PublicDomain:
		l = must(licence.PublicDomain, "")
	default:
		text := t.LicenseURL + " " + t.LicenseNotice
		if cc, _, ok := ccFromPage(text); ok {
			l = cc
		} else if fr, ok := licence.FromRights(t.LicenseNotice); ok && fr.Type == licence.CreativeCommons {
			l = fr
			l.URL = firstNonEmpty(t.LicenseURL)
		} else {
			return mapped{}, false
		}
		if l.Type == licence.PublicDomain && t.License != nil {
			return mapped{}, false // the link says public domain and the summary does not
		}
		id := strings.ToUpper(l.SPDX)
		if t.License != nil && ((t.License.CommercialUse == "not-allowed" && !strings.Contains(id, "-NC")) ||
			(t.License.Derivatives == "not-allowed" && !strings.Contains(id, "-ND"))) {
			return mapped{}, false
		}
	}
	if l.Type != licence.PublicDomain {
		l.Attribution = helloaoAttribution(t, l)
	}
	m.Licence = l.WithAIWords(m.Rights)
	return m, true
}

// helloaoRights is what the source says, with the API's own words.
func helloaoRights(t helloaoTranslation) string {
	var r []string
	add := func(k, v string) {
		if strings.TrimSpace(v) != "" {
			r = append(r, k+": "+strings.TrimSpace(v))
		}
	}
	add("Licence URL", t.LicenseURL)
	add("Licence notice", t.LicenseNotice)
	add("Licence notes", t.LicenseNotes)
	add("Website", t.Website)
	if t.License != nil {
		r = append(r, "Terms detected by the API: attribution "+t.License.Attribution+"; commercial use "+t.License.CommercialUse+
			"; derivatives "+t.License.Derivatives+"; share-alike "+strconv.FormatBool(t.License.Copyleft)+
			"; public domain "+strconv.FormatBool(t.License.PublicDomain))
	}
	r = append(r, "Source: "+helloaoName+" (AO Lab), https://bible.helloao.org/")
	return strings.Join(r, "\n")
}

func helloaoAttribution(t helloaoTranslation, l licence.Licence) string {
	parts := []string{firstNonEmpty(t.LicenseNotice, t.EnglishName, t.Name, t.ID)}
	if l.SPDX != "" {
		parts = append(parts, l.SPDX)
	}
	if l.URL != "" {
		parts = append(parts, l.URL)
	}
	parts = append(parts, "from the "+helloaoName+", bible.helloao.org")
	return strings.Join(parts, ", ")
}

// installHelloAO downloads a translation's complete.json, one download at a time, converts it to
// USFM in a temporary folder and installs that. Nothing reaches the library unless the whole
// download and conversion succeed.
func (s *Service) installHelloAO(ctx context.Context, key string, it Item, o bible.InstallOptions) (bible.Meta, []string, error) {
	s.apiMu.Lock()
	defer s.apiMu.Unlock()
	dir, err := os.MkdirTemp("", "glossa-helloao-*")
	if err != nil {
		return bible.Meta{}, nil, err
	}
	defer os.RemoveAll(dir)
	path := filepath.Join(dir, "complete.json")
	if _, err := s.download(ctx, key, helloaoComplete(it), path, 0); err != nil {
		return bible.Meta{}, nil, err
	}
	s.setProgress(key, func(p *Progress) { p.Phase = "converting" })
	usfm := filepath.Join(dir, "usfm")
	warnings, err := helloaoToUSFM(path, usfm)
	if err != nil {
		return bible.Meta{}, nil, err
	}
	o.Path, o.Format = usfm, "usfm"
	m, more, err := s.lib.Install(ctx, o)
	return m, append(warnings, more...), err
}

// helloaoToUSFM writes one USFM file per book of the downloaded complete.json into dir. The Rust
// core converts it (core/src/bible/helloao.rs).
func helloaoToUSFM(path, dir string) ([]string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var out struct {
		Files []struct {
			Name string `json:"name"`
			Text string `json:"text"`
		} `json:"files"`
		Warnings []string `json:"warnings"`
	}
	if err := biblecore.CallData(map[string]any{"op": "helloao_usfm"}, data, &out); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	for _, f := range out.Files {
		if err := os.WriteFile(filepath.Join(dir, filepath.Base(f.Name)), []byte(f.Text), 0o644); err != nil {
			return out.Warnings, err
		}
	}
	return out.Warnings, nil
}
