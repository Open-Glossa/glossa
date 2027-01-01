// Package dbl is the dbl.* commands, for the Digital Bible Library API 4.0, written from its public reference
// (https://app.thedigitalbiblelibrary.org/static/docs/). What an individual can do is limited:
//
//   - Listing public and open-access entries needs no account.
//   - Everything else (owned and publishable entries, entry details with licences, downloading a
//     text bundle) needs an organisation's API token and secret, which only an organisation
//     administrator can create, and a licence the organisation holds.
//
// The older email-and-key login is deprecated and is not supported: its key is equivalent to the
// account password. See docs/integrations.md.
// The client is in the Rust core (core/src/integrations/dbl.rs).
package dbl

import (
	"context"
	"encoding/json"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/rustcore"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

// DefaultBaseURL is the library's API.
const DefaultBaseURL = "https://thedigitalbiblelibrary.org/api"

// ListKind selects an entry list.
type ListKind string

const (
	Public      ListKind = "public_entries_list"      // non-confidential entries, visible without an account
	OpenAccess  ListKind = "open_access_entries_list" // entries licensed for unrestricted public access
	Owned       ListKind = "owned_entries_list"       // entries owned by the credentials' organisation
	Publishable ListKind = "publishable_entries_list" // entries the organisation is licensed to publish
)

// Credentials are an organisation's API token and secret key.
type Credentials struct {
	Token  string
	Secret string
}

// Entry is one item in an entry list, using the fields the reference documents for lists.
type Entry struct {
	ID           string `json:"id"`
	Name         string `json:"name"`
	Type         string `json:"type,omitempty"`
	LanguageName string `json:"language_name,omitempty"`
	LanguageCode string `json:"language_code,omitempty"`
	CountryName  string `json:"country_name,omitempty"`
	RightsHolder string `json:"rights_holder,omitempty"`
	Href         string `json:"href,omitempty"`
	Latest       bool   `json:"latest"`
	Obsolete     bool   `json:"obsolete"`
	Confidential bool   `json:"confidential"`
}

const (
	tokenName  = "dbl.token"
	secretName = "dbl.secret"
	maxBundle  = 512 << 20
)

// Option customises Register, mainly for tests.
type Option func(*service)

func WithBaseURL(u string) Option { return func(s *service) { s.baseURL = u } }

type service struct {
	secrets secrets.Store
	baseURL string
	core    *rustcore.Core
}

// Register adds the dbl.* commands.
func Register(r *command.Registry, s secrets.Store, opts ...Option) {
	svc := &service{secrets: s, baseURL: DefaultBaseURL, core: rustcore.New()}
	for _, o := range opts {
		o(svc)
	}
	r.Add(
		command.Define("dbl.set_credentials", "Store a Digital Bible Library organisation API token and secret in the system keychain.", false, svc.setCredentials),
		command.Define("dbl.clear_credentials", "Remove the stored Digital Bible Library credentials.", false, svc.clearCredentials),
		command.Define("dbl.status", "Show which Digital Bible Library features are available with your credentials.", false, svc.status),
		command.Define("dbl.entries", "List Digital Bible Library entries (public and open-access need no account).", false, svc.entries),
		command.Define("dbl.entry", "Show one entry with its revisions and licences (needs organisation credentials).", false, svc.entry),
		command.Define("dbl.download", "Download an entry's latest text bundle (zip) to a file (needs organisation credentials and a licence).", false, svc.download),
	)
}

func (s *service) creds() Credentials {
	tok, err1 := s.secrets.Get(tokenName)
	sec, err2 := s.secrets.Get(secretName)
	if err1 != nil || err2 != nil {
		return Credentials{}
	}
	return Credentials{Token: tok, Secret: sec}
}

// call runs one request in the Rust core, signed with the stored credentials if there are any.
func (s *service) call(ctx context.Context, request map[string]any, out any) error {
	c := s.creds()
	return s.core.Call(ctx, map[string]any{"service": "dbl", "request": request,
		"client": map[string]any{"base": s.baseURL, "token": c.Token, "secret": c.Secret}}, out)
}

type CredParams struct {
	Token  string `json:"token" required:"true" desc:"Organisation API token (created by an organisation administrator under Admin, Organizations, Roles)"`
	Secret string `json:"secret" required:"true" desc:"The secret key shown once when the token was created"`
}

type OKResult struct {
	Stored bool `json:"stored"`
}

func (s *service) setCredentials(_ context.Context, _ *command.Env, p CredParams) (OKResult, error) {
	if err := s.secrets.Set(tokenName, p.Token); err != nil {
		return OKResult{}, command.Errorf("failed", "could not save to the system keychain: %v", err)
	}
	if err := s.secrets.Set(secretName, p.Secret); err != nil {
		return OKResult{}, command.Errorf("failed", "could not save to the system keychain: %v", err)
	}
	return OKResult{Stored: true}, nil
}

func (s *service) clearCredentials(_ context.Context, _ *command.Env, _ struct{}) (OKResult, error) {
	for _, n := range []string{tokenName, secretName} {
		if err := s.secrets.Delete(n); err != nil {
			return OKResult{}, command.Errorf("failed", "could not update the system keychain: %v", err)
		}
	}
	return OKResult{}, nil
}

type StatusResult struct {
	HasCredentials bool     `json:"has_credentials"`
	Available      []string `json:"available" desc:"Commands that can work with what is configured"`
	Unavailable    []string `json:"unavailable,omitempty" desc:"Features that need an organisation account"`
}

func (s *service) status(_ context.Context, _ *command.Env, _ struct{}) (StatusResult, error) {
	res := StatusResult{HasCredentials: s.creds() != Credentials{},
		Available: []string{"dbl.entries (public, open_access)"}}
	if res.HasCredentials {
		res.Available = []string{"dbl.entries (all lists)", "dbl.entry", "dbl.download"}
		return res, nil
	}
	res.Unavailable = []string{"dbl.entries (owned, publishable)", "dbl.entry", "dbl.download"}
	return res, nil
}

type EntriesParams struct {
	List   string `json:"list,omitempty" enum:"public,open_access,owned,publishable" desc:"Which list; default public"`
	Type   string `json:"type,omitempty" enum:"text,audio" desc:"Only entries of this type: text or audio"`
	Latest bool   `json:"latest,omitempty" desc:"Only the latest revision of each entry"`
}

type EntryItem struct {
	Entry
	Licence licence.Licence `json:"licence"`
}

type EntriesResult struct {
	List    string      `json:"list"`
	Entries []EntryItem `json:"entries"`
}

var kinds = map[string]ListKind{"": Public, "public": Public, "open_access": OpenAccess, "owned": Owned, "publishable": Publishable}

func (s *service) entries(ctx context.Context, _ *command.Env, p EntriesParams) (EntriesResult, error) {
	kind := kinds[p.List]
	var list []Entry
	err := s.call(ctx, map[string]any{"op": "entries", "kind": kind, "type": p.Type, "latest": p.Latest}, &list)
	if err != nil {
		return EntriesResult{}, err
	}
	res := EntriesResult{List: string(kind), Entries: make([]EntryItem, len(list))}
	for i, e := range list {
		res.Entries[i] = EntryItem{Entry: e, Licence: entryLicence(e, kind)}
	}
	return res, nil
}

// entryLicence is a cautious starting licence. Open-access entries are free to read but their
// specific terms live in the entry's own metadata, so the user must confirm before reuse.
func entryLicence(e Entry, kind ListKind) licence.Licence {
	l, _ := licence.Defaults(licence.Unknown, "")
	if kind == OpenAccess {
		l, _ = licence.Defaults(licence.OpenOther, "")
	}
	l.RightsHolder = e.RightsHolder
	l.URL = "https://app.thedigitalbiblelibrary.org"
	l.Commercial = false
	return l
}

type EntryParams struct {
	ID string `json:"id" required:"true" desc:"DBL entry ID"`
}

type EntryResult struct {
	ID     string          `json:"id"`
	Detail json.RawMessage `json:"detail" desc:"The entry record as the API returned it, with revisions and licences"`
}

func (s *service) entry(ctx context.Context, _ *command.Env, p EntryParams) (EntryResult, error) {
	var raw string
	if err := s.call(ctx, map[string]any{"op": "entry", "id": p.ID}, &raw); err != nil {
		return EntryResult{}, err
	}
	return EntryResult{ID: p.ID, Detail: json.RawMessage(raw)}, nil
}

type DownloadParams struct {
	Entry   string `json:"entry" required:"true" desc:"DBL entry ID"`
	Licence string `json:"licence" required:"true" desc:"A licence ID your organisation holds with publisher rights, or \"owner\" for entries it owns (the Digital Bible Library calls it a license)"`
	Dest    string `json:"dest" required:"true" desc:"File to write the zip bundle to; it must not already exist"`
}

type DownloadResult struct {
	Path    string          `json:"path"`
	Bytes   int64           `json:"bytes"`
	Licence licence.Licence `json:"licence"`
}

func (s *service) download(ctx context.Context, _ *command.Env, p DownloadParams) (DownloadResult, error) {
	dest, err := filepath.Abs(p.Dest)
	if err != nil {
		return DownloadResult{}, command.Errorf("bad_params", "%v", err)
	}
	var n int64
	err = s.call(ctx, map[string]any{"op": "download", "entry": p.Entry, "licence": p.Licence, "dest": dest, "max": maxBundle}, &n)
	if err != nil {
		return DownloadResult{}, err
	}
	l, _ := licence.Defaults(licence.Unknown, "")
	l.Commercial = false
	return DownloadResult{Path: dest, Bytes: n, Licence: l}, nil
}
