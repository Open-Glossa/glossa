// Package picture keeps the pictures of notes and sermons (ADR 0021, T72). A picture is stored once in the library, named by
// the SHA-256 of its bytes: the pictures table says what it is (and is logged and synced like any other row), picture_data
// holds this device's copy of the bytes. A note names a picture with one Markdown line (refs.go). Checking, cleaning and
// keeping pictures is done by the Rust core (core/src/commands/picture).
package picture

import (
	"context"
	"encoding/base64"
	"errors"
	"fmt"
	"log/slog"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// MaxBytes is the largest picture: 10 MB, the size of the file as given.
const MaxBytes = 10 << 20

// Info describes a picture.
type Info struct {
	ID      string `json:"id" desc:"The SHA-256 of the picture's stored bytes"`
	Mime    string `json:"mime"`
	Size    int64  `json:"size_bytes"`
	Width   int    `json:"width" desc:"Pixels; 0 when an SVG says no size"`
	Height  int    `json:"height"`
	Present bool   `json:"present" desc:"This device has the picture's bytes; false while it is on its way from another device"`
}

// Register adds the picture commands.
func Register(r *command.Registry) {
	r.Add(
		command.Define("picture.add", "Keep a picture (PNG, JPEG, GIF, WebP or SVG, up to 10 MB) in the library, from base64 data or a file, and return its id. The same picture added twice is kept once. An SVG is cleaned of scripts and links to other places.", true, add),
		command.Define("picture.get", "Read a picture: its type, size and, when this device has it, its bytes as base64. Not for other apps: they see a note's picture as [picture: caption].", false, get),
		command.Define("picture.cleanup", "Remove the pictures that no note, sermon, bin or note history uses any more. This runs by itself when something is deleted for good.", true, cleanup),
	)
}

func needStore(env *command.Env) error {
	if env.Store == nil {
		return command.Errorf("unavailable", "no library is open")
	}
	return nil
}

// TooLarge is the error for a picture over the limit; it names the limit.
func TooLarge(n int64) *command.Error {
	return command.Errorf("too_large", "This picture is %s. Pictures can be up to %d MB.", sizeText(n), MaxBytes>>20)
}

func sizeText(n int64) string {
	if n >= 1<<20 {
		return fmt.Sprintf("%.1f MB", float64(n)/(1<<20))
	}
	return fmt.Sprintf("%d KB", (n+1023)/1024)
}

type AddParams struct {
	Data string `json:"data,omitempty" desc:"The picture's bytes, base64"`
	Path string `json:"path,omitempty" desc:"Or a file to read it from"`
}

type AddResult struct {
	Info
	Existed bool `json:"existed" desc:"The library already had this picture"`
}

func add(ctx context.Context, env *command.Env, p AddParams) (AddResult, error) {
	if err := needStore(env); err != nil {
		return AddResult{}, err
	}
	res, err := store.Write[AddResult](ctx, env.Store, "picture.add", p)
	return res, asError(err)
}

// asError gives a failure of the core the form callers in Go test for.
func asError(err error) error {
	var core *store.CoreError
	if errors.As(err, &core) {
		return command.Errorf(core.Code, "%s", core.Message)
	}
	return err
}

// Add checks, cleans and keeps a picture.
func Add(ctx context.Context, st *store.Store, data []byte) (AddResult, error) {
	if int64(len(data)) > MaxBytes {
		return AddResult{}, TooLarge(int64(len(data)))
	}
	res, err := store.Write[AddResult](ctx, st, "picture.add", AddParams{Data: base64.StdEncoding.EncodeToString(data)})
	return res, asError(err)
}

type GetParams struct {
	ID string `json:"id" required:"true" desc:"The picture's id"`
}

type GetResult struct {
	Info
	Data string `json:"data,omitempty" desc:"The bytes, base64; left out while the picture is on its way"`
}

func get(ctx context.Context, env *command.Env, p GetParams) (GetResult, error) {
	if err := needStore(env); err != nil {
		return GetResult{}, err
	}
	res, err := store.Read[GetResult](ctx, env.Store, "picture.get", p)
	return res, asError(err)
}

// Lookup reads a picture's description and whether this device has its bytes.
func Lookup(ctx context.Context, st *store.Store, id string) (Info, error) {
	in, err := store.Read[Info](ctx, st, "picture.lookup", GetParams{ID: id})
	return in, asError(err)
}

// Bytes returns a picture's description and bytes; ok is false while this device has no copy.
func Bytes(ctx context.Context, st *store.Store, id string) (Info, []byte, bool, error) {
	got, err := store.Read[GetResult](ctx, st, "picture.get", GetParams{ID: id})
	if err != nil || !got.Present {
		return got.Info, nil, false, asError(err)
	}
	data, err := base64.StdEncoding.DecodeString(got.Data)
	return got.Info, data, err == nil, err
}

// Collect removes the pictures nothing uses: not a note or sermon, not one in the bin, not a version in a note's history. Each
// is marked deleted (a logged change, so other devices drop their copies too) and this device's bytes are removed. It runs
// after something is deleted for good; a picture a note in the bin uses stays until that note is gone.
func Collect(ctx context.Context, st *store.Store) (int, error) {
	var n int
	err := st.WriteCommandAs(ctx, "picture.cleanup", "picture.collect", struct{}{}, &n)
	return n, asError(err)
}

func cleanup(ctx context.Context, env *command.Env, _ struct{}) (struct {
	Removed int `json:"removed" desc:"Pictures nothing used any more"`
}, error) {
	var out struct {
		Removed int `json:"removed" desc:"Pictures nothing used any more"`
	}
	if err := needStore(env); err != nil {
		return out, err
	}
	n, err := Collect(ctx, env.Store)
	out.Removed = n
	return out, err
}

// Reconcile settles this device's pictures with its notes after changes from other devices arrived. A picture another device
// deleted that a note here still uses comes back (the note wins: nothing a note uses is ever lost), and the bytes of a picture
// that is deleted and unused are removed from this device.
func Reconcile(ctx context.Context, st *store.Store) error {
	return asError(st.WriteCommandAs(ctx, "picture.restore", "picture.reconcile", struct{}{}, nil))
}

// ask runs a command of the core that needs no library. A failure is a fault in the core.
func ask[T any](name string, params map[string]any) (T, error) {
	out, err := store.Pure[T]("picture."+name, params)
	if err != nil {
		slog.Warn("picture handling failed", "command", name, "error", err)
	}
	return out, err
}

// ValidID tells whether s looks like a picture id.
func ValidID(s string) bool {
	if len(s) != 64 {
		return false
	}
	return strings.Trim(s, "0123456789abcdef") == ""
}
