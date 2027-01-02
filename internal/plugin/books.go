package plugin

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// glossa.books.add (the books.add permission, ADR 0017 addendum of T56a): a plugin hands Glossa a book file it holds as a handle and
// a few details about the book, and Glossa adds it the way the person adds a book by hand: it is copied into the library folder and
// scanned (library.add_files), so the format check and the duplicate rule are the ones for any book. There is no call here that
// changes or removes a book: the details only fill in a book this call has just added, and a book that was already in the library is
// left exactly as it is.

// BooksIntoEnv is for tests of the whole app: the folder books a plugin adds are copied into, so a test never writes in the person's
// Documents folder. Without it (and without Manager.BooksInto) the library folder in Documents is used.
const BooksIntoEnv = "GLOSSA_PLUGIN_BOOKS_INTO"

// maxAddBytes is the largest file a plugin may add (what a plugin can hold at once). Tests lower it.
var maxAddBytes = int64(maxHeldFile)

// NewBook is a book a plugin wants added.
type NewBook struct {
	Name      string   `json:"name"` // the file's name, with its extension; the extension says the format
	Data      []byte   `json:"-"`
	Title     string   `json:"title"`
	Subtitle  string   `json:"subtitle"`
	Authors   []string `json:"authors"`
	Publisher string   `json:"publisher"`
	ISBN      string   `json:"isbn"`
	Series    string   `json:"series"`
	SeriesNo  string   `json:"seriesNo"`
	Language  string   `json:"language"`
	Year      int      `json:"year"`
}

// AddedBook says what happened. Added is false when the library already had this exact file; ID is the library book either way.
type AddedBook struct {
	ID    string
	Added bool
}

// booksAdd is the plugin-facing call. in is what the plugin gave; the file is the bytes behind its handle.
func (r *Runtime) booksAdd(ctx context.Context, in map[string]any, file []byte) (any, error) {
	if r.svc.Books == nil {
		return nil, errors.New("there is no library open")
	}
	var b NewBook
	if err := askInto(&b, "books.new", in); err != nil {
		return nil, err
	}
	b.Data = file
	got, err := r.svc.Books.Add(ctx, b)
	if err != nil {
		return nil, err
	}
	return map[string]any{"bookId": got.ID, "added": got.Added, "alreadyThere": !got.Added}, nil
}

// askInto is askCore for a question that takes no command, read into out.
func askInto(out any, name string, args ...any) error {
	v, err := askCore(nil, name, args...)
	if err != nil {
		return err
	}
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	return json.Unmarshal(data, out)
}

// registryBooks adds books through the library's own commands.
type registryBooks struct {
	reg  *command.Registry
	env  *command.Env
	into string
}

func (b registryBooks) run(ctx context.Context, id string, params, out any) error {
	raw, err := json.Marshal(params)
	if err != nil {
		return err
	}
	res, err := b.reg.Run(ctx, b.env, id, raw)
	if err != nil {
		var ce *command.Error
		if errors.As(err, &ce) {
			return errors.New(ce.Message)
		}
		return err
	}
	if out == nil {
		return nil
	}
	back, err := json.Marshal(res)
	if err != nil {
		return err
	}
	return json.Unmarshal(back, out)
}

func (b registryBooks) Add(ctx context.Context, nb NewBook) (AddedBook, error) {
	if b.env == nil || b.env.Store == nil {
		return AddedBook{}, errors.New("there is no library open")
	}
	var name string
	if err := askInto(&name, "books.check", nb.Name, nb.Data[:min(len(nb.Data), 4096)], len(nb.Data), maxAddBytes); err != nil {
		return AddedBook{}, err
	}
	sum := sha256.Sum256(nb.Data)
	hash := hex.EncodeToString(sum[:])
	if id, err := b.bookWith(ctx, hash); err != nil || id != "" {
		return AddedBook{ID: id}, err // the library has this exact file: it is left as it is
	}
	tmp, err := os.MkdirTemp("", "glossa-plugin-book-")
	if err != nil {
		return AddedBook{}, err
	}
	defer os.RemoveAll(tmp)
	src := filepath.Join(tmp, name)
	if err := os.WriteFile(src, nb.Data, 0o600); err != nil {
		return AddedBook{}, err
	}
	var added struct {
		Added  int `json:"added"`
		Errors []struct {
			Error string `json:"error"`
		} `json:"errors"`
	}
	if err := b.run(ctx, "library.add_files", map[string]any{"files": []string{src}, "into": b.into}, &added); err != nil {
		return AddedBook{}, err
	}
	id, err := b.bookWith(ctx, hash)
	if err != nil {
		return AddedBook{}, err
	}
	if id == "" {
		why := "OpenGlossa could not add that book"
		if len(added.Errors) > 0 {
			why += ": " + added.Errors[0].Error
		}
		return AddedBook{}, errors.New(why)
	}
	b.describe(ctx, id, nb)
	return AddedBook{ID: id, Added: true}, nil
}

// bookWith finds the live library book that has a file with this hash ("" when none).
func (b registryBooks) bookWith(ctx context.Context, hash string) (string, error) {
	var id string
	rows, err := b.env.Store.Query(ctx, `SELECT f.item_id FROM files f JOIN items i ON i.id = f.item_id
		WHERE f.sha256 = ? AND f.deleted_at IS NULL AND i.deleted_at IS NULL ORDER BY f.id LIMIT 1`, hash)
	if err != nil {
		return "", err
	}
	defer rows.Close()
	if rows.Next() {
		err = rows.Scan(&id)
	}
	if err == nil {
		err = rows.Err()
	}
	return id, err
}

// describe puts the details the plugin gave on the book this call added. It never fails the add: the book is in either way.
func (b registryBooks) describe(ctx context.Context, id string, nb NewBook) {
	var p map[string]any
	if askInto(&p, "books.describe", id, nb) == nil && p != nil {
		_ = b.run(ctx, "library.update_item", p, nil)
	}
}
