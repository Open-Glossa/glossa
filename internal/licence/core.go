package licence

import (
	"encoding/json"
	"errors"

	"github.com/Perlsowisdom/glossa/internal/sqldriver"
)

// ask runs one of the Rust core's licence functions, which need no library.
func ask[T any](name string, params any) (T, error) {
	var reply struct {
		OK  T       `json:"ok"`
		Err *string `json:"err"`
	}
	request, err := json.Marshal(map[string]any{"name": name, "params": params, "context": map[string]any{
		"device": "", "command": name, "now": 0, "hlc": "", "deleted": 0,
	}})
	if err != nil {
		return reply.OK, err
	}
	raw, err := sqldriver.Command(nil, request)
	if err != nil {
		return reply.OK, err
	}
	if err := json.Unmarshal([]byte(raw), &reply); err != nil {
		return reply.OK, err
	}
	if reply.Err != nil {
		return reply.OK, errors.New(*reply.Err)
	}
	return reply.OK, nil
}

// answer is ask for a question that has an answer for any licence. It stops the command when the core
// cannot give one, so that nothing is allowed by mistake.
func answer[T any](name string, params any) T {
	out, err := ask[T](name, params)
	if err != nil {
		panic("licence: " + err.Error())
	}
	return out
}

// derived is everything the core works out from one licence.
type derived struct {
	NeedsAttribution bool     `json:"needs_attribution"`
	Attribution      string   `json:"attribution"`
	AI               AIUse    `json:"ai"`
	AIStated         AIUse    `json:"ai_stated"`
	AICapped         bool     `json:"ai_capped"`
	CapPercent       float64  `json:"cap_percent"`
	CapDays          int      `json:"cap_days"`
	Info             KindInfo `json:"info"`
	WorkInfo         KindInfo `json:"work_info"`
}

func (l Licence) describe() derived {
	return answer[derived]("licence.describe", map[string]any{"licence": l})
}
