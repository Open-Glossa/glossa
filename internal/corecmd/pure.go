package corecmd

import (
	"database/sql"
	"encoding/json"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/sqldriver"
)

// Pure runs a hidden Rust command that needs no library, for Go code that has its work done in
// the core, and reads its result into out. A command.Error keeps its code.
func Pure(id string, params, out any) error {
	return On(nil, id, params, out)
}

// On is Pure for a command that reads or writes a database that is not the library, which the
// caller has opened on c and holds any transaction for.
func On(c *sql.Conn, id string, params, out any) error {
	raw, err := json.Marshal(map[string]any{"id": id, "params": params, "data_dir": ""})
	if err != nil {
		return err
	}
	reply, err := sqldriver.Command(c, raw)
	if err != nil {
		return err
	}
	var got struct {
		OK    json.RawMessage `json:"ok"`
		Error *command.Error  `json:"error"`
	}
	if err := json.Unmarshal([]byte(reply), &got); err != nil {
		return err
	}
	if got.Error != nil {
		return got.Error
	}
	return json.Unmarshal(got.OK, out)
}
