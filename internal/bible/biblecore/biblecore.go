// Package biblecore calls the Bible part of the Rust core (core/src/bible).
package biblecore

import (
	"encoding/json"
	"errors"
)

// Call runs one request, a struct with an "op" field, and decodes the result into out.
func Call(request, out any) error { return CallData(request, nil, out) }

// CallData is Call with bytes that travel beside the request, such as source files.
func CallData(request any, data []byte, out any) error {
	req, err := json.Marshal(request)
	if err != nil {
		return err
	}
	var reply struct {
		OK  json.RawMessage `json:"ok"`
		Err string          `json:"err"`
	}
	if err := json.Unmarshal([]byte(call(string(req), data)), &reply); err != nil {
		return err
	}
	if reply.Err != "" {
		return errors.New(reply.Err)
	}
	return json.Unmarshal(reply.OK, out)
}
