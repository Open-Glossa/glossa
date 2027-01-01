package plugin

import "encoding/json"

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
}

type coreReply struct {
	Problems []string `json:"problems"`
	Error    string   `json:"error"`
	Kind     string   `json:"kind"`
	Host     string   `json:"host"`
	Port     int      `json:"port"`
	Lines    []string `json:"lines"`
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
