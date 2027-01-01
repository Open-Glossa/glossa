// Package booksource is what the free book sources (internal/gutenberg, internal/ccel) share: the
// link to the Rust core, which keeps their caches and makes their requests (core/src/sources), and
// adding a downloaded book to the library.
package booksource

import (
	"context"
	"encoding/json"
	"sort"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// Book is what a source's "get" operation answers.
type Book struct {
	Work struct {
		ID     string `json:"id"`
		Title  string `json:"title"`
		Author string `json:"author"`
	} `json:"work"`
	Rights string `json:"rights"`
	Size   int64  `json:"size"`
	Page   string `json:"page"`
	Into   string `json:"into"`
	Path   string `json:"path"`
}

// Licence is what a source's books are recorded with.
type Licence struct {
	RightsHolder, URL, Attribution string
}

// Add adds the downloaded file to the library as public domain. It returns the library item, and
// false when the book was already there.
func Add(ctx context.Context, env *command.Env, r *command.Registry, path, into string, l Licence) (string, bool, error) {
	var add struct {
		Added int   `json:"added"`
		Since int64 `json:"since"`
	}
	if err := run(ctx, env, r, "library.add_files", map[string]any{"files": []string{path}, "into": into}, &add); err != nil {
		return "", false, err
	}
	if add.Added == 0 {
		return "", false, nil
	}
	var items struct {
		Items []struct {
			ID string `json:"id"`
		} `json:"items"`
	}
	if err := run(ctx, env, r, "library.items", map[string]any{"added_since": add.Since}, &items); err != nil {
		return "", false, err
	}
	if len(items.Items) == 0 {
		return "", true, nil
	}
	ids := make([]string, len(items.Items))
	for i, it := range items.Items {
		ids[i] = it.ID
	}
	sort.Strings(ids)
	if err := run(ctx, env, r, "library.set_licence", map[string]any{"item_ids": ids, "type": "public_domain",
		"rights_holder": l.RightsHolder, "url": l.URL, "attribution": l.Attribution}, nil); err != nil {
		return ids[0], true, err
	}
	return ids[0], true, nil
}

func run(ctx context.Context, env *command.Env, r *command.Registry, id string, params, out any) error {
	raw, err := json.Marshal(params)
	if err != nil {
		return err
	}
	res, err := r.Run(ctx, env, id, raw)
	if err != nil {
		return err
	}
	if out == nil {
		return nil
	}
	b, err := json.Marshal(res)
	if err != nil {
		return err
	}
	return json.Unmarshal(b, out)
}
