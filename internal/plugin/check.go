package plugin

import (
	"encoding/json"
	"errors"
)

// coreRequest is one question for the core's checks (core/src/manifest.rs). Op says which of the other fields count.
type coreRequest struct {
	Op string `json:"op"`

	Manifest     *Manifest `json:"manifest,omitempty"`
	BuiltIn      bool      `json:"builtIn"`
	Version      string    `json:"version"`
	CiteReserved bool      `json:"citeReserved"`
	CiteOffer    bool      `json:"citeOffer"`

	Dialog *DialogSpec `json:"dialog,omitempty"`
	OAuth  *OAuthDecl  `json:"oauth,omitempty"`
	Perm   string      `json:"perm"`
	What   string      `json:"what"`
	Text   string      `json:"text"`
	Max    int         `json:"max"`
	Name   string      `json:"name"`
	Entry  *StoreEntry `json:"entry,omitempty"`
	URLOk  bool        `json:"urlOk"`

	// Network rules (core/src/netrules.rs).
	Scheme     string            `json:"scheme"`
	Host       string            `json:"host"`
	Port       any               `json:"port,omitempty"`
	User       bool              `json:"user"`
	Hosts      []string          `json:"hosts"`
	Ports      []int             `json:"ports"`
	IP         string            `json:"ip"`
	Number     int               `json:"-"`
	AllowHTTP  bool              `json:"allowHttp"`
	Method     string            `json:"method"`
	Headers    map[string]string `json:"headers"`
	Status     int               `json:"status"`
	RetryAfter *string           `json:"retryAfter"`
	Body       string            `json:"body"`

	// Sign-in (core/src/signin.rs).
	Declared   []string `json:"declared"`
	Asked      any      `json:"asked"`
	CodeError  string   `json:"codeError"`
	Code       string   `json:"code"`
	OK         bool     `json:"ok"`
	TokenError string   `json:"tokenError"`
	Access     string   `json:"access"`
	TokenType  string   `json:"tokenType"`
	ExpiresIn  int64    `json:"expiresIn"`
	ExpiresAt  int64    `json:"expiresAt"`
	Now        int64    `json:"now"`
	Stale      bool     `json:"stale"`
	Same       bool     `json:"same"`
	CanRefresh bool     `json:"canRefresh"`

	// Items and reading (core/src/plugin_items.rs).
	Args []any `json:"args"`
	Ran  []any `json:"ran"`
}

type coreReply struct {
	Problems   []string `json:"problems"`
	Error      string   `json:"error"`
	Kind       string   `json:"kind"`
	Host       string   `json:"host"`
	Number     int      `json:"port"`
	Wait       *uint64  `json:"wait"`
	LifetimeMs int64    `json:"lifetimeMs"`
	Call       *struct {
		Command string          `json:"command"`
		Params  json.RawMessage `json:"params"`
	} `json:"call"`
	Value    json.RawMessage `json:"value"`
	FailedAt *int            `json:"failed"`
	Lines    []string        `json:"lines"`
	// SyncRefused says a sync plugin may not have this permission.
	SyncRefused bool `json:"syncRefused"`
	// Failed says the core could not answer, so nothing may be taken as fine.
	Failed bool `json:"-"`
}

// problem is what to tell the person when something is wrong.
func (r coreReply) problem() string {
	if r.Failed || r.Error == "" {
		return "The plugin could not be checked."
	}
	return r.Error
}

func coreCheck(request coreRequest) coreReply {
	var r coreReply
	data, err := json.Marshal(request)
	if err != nil || json.Unmarshal([]byte(corePluginCheck(data)), &r) != nil {
		return coreReply{Failed: true}
	}
	return r
}

// coreRule asks a question whose answer is yes, or why not.
func coreRule(request coreRequest) error {
	r := coreCheck(request)
	if r.Failed || r.Error != "" {
		return errors.New(r.problem())
	}
	return nil
}

func keys[K comparable, V any](m map[K]V) []K {
	out := make([]K, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}
