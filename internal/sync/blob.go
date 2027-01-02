package sync

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

// The work here is done by the Rust core (core/src/sync/blob.rs).
//
// Blobs are large files (books, Bible modules) kept in <folder>/Glossa Sync/blobs/, content-addressed
// by the SHA-256 of the plain file, encrypted with the folder's key (ADR 0013).
//
// A blob is a run of chunk files, `<sha>.000000.c`, `<sha>.000001.c`, ..., each at most BlobChunk
// bytes of the plain file, compressed and encrypted on its own, then one manifest, `<sha>.m`, written
// last. The manifest is what makes the blob exist: a reader that finds no manifest sees nothing, so an
// upload cut short is never mistaken for a whole blob, and the next attempt finishes it. Memory stays
// at about one chunk whatever the file's size. The manifest lists the hash of every chunk, so a chunk
// that is missing, cut short, altered or swapped for another is refused, and the finished file is
// checked against the blob's name before it is put in place.

const (
	kindBlob         = 'B'
	kindBlobManifest = 'M'

	blobsDir         = "blobs"
	defaultBlobChunk = 4 << 20
	maxBlobChunk     = 64 << 20
)

var shaRE = regexp.MustCompile(`^[0-9a-f]{64}$`)

func blobManifestName(sha string) string { return blobsDir + "/" + sha + ".m" }
func blobChunkName(sha string, i int) string {
	return fmt.Sprintf("%s/%s.%06d.c", blobsDir, sha, i)
}

// hashFile hashes a file in a stream.
func hashFile(path string) (string, int64, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", 0, err
	}
	defer f.Close()
	h := sha256.New()
	n, err := io.Copy(h, f)
	return hex.EncodeToString(h.Sum(nil)), n, err
}

// errChanged is returned when a file is not what its hash says: it was edited or replaced since.
var errChanged = errors.New("the file changed while it was being read")

// putBlob uploads a file as a blob unless the folder already has it. The file must hash to sha. It
// reports whether anything was written; advance is told how many plain bytes were handled.
func (e *Engine) putBlob(ctx context.Context, sha, path string, advance func(int64)) (bool, error) {
	out, err := e.run(ctx, taskSpec{Work: "put", SHA: sha, Path: path, Chunk: e.blobChunk()}, nil, advance)
	return err == nil && len(out) == 1 && out[0] == 1, err
}

// putBlobData is putBlob for bytes already in memory (a picture, at most 10 MB).
func (e *Engine) putBlobData(ctx context.Context, sha string, data []byte, advance func(int64)) (bool, error) {
	out, err := e.run(ctx, taskSpec{Work: "put", SHA: sha, Chunk: e.blobChunk()}, data, advance)
	return err == nil && len(out) == 1 && out[0] == 1, err
}

// getBlob downloads a blob into a temporary file in dir and returns its path. The file has been
// checked against the manifest chunk by chunk and against the blob's name as a whole; if anything
// is wrong the temporary file is deleted and nothing is left behind. The caller moves it into place.
func (e *Engine) getBlob(ctx context.Context, sha, dir string, advance func(int64)) (string, error) {
	out, err := e.run(ctx, taskSpec{Work: "get", SHA: sha, Dir: dir}, nil, advance)
	return string(out), err
}

// getBlobData downloads a blob of at most limit bytes into memory (a picture), checked as getBlob checks a file.
func (e *Engine) getBlobData(ctx context.Context, sha string, limit int64, advance func(int64)) ([]byte, error) {
	return e.run(ctx, taskSpec{Work: "get_data", SHA: sha, Limit: limit}, nil, advance)
}

// removeBlob deletes a blob: the manifest first, so it stops existing at once, then its chunks.
func (e *Engine) removeBlob(ctx context.Context, sha string) error {
	_, err := e.run(ctx, taskSpec{Work: "remove", SHA: sha}, nil, nil)
	return err
}

// blobsInFolder lists the hashes of the whole blobs in the folder.
func (e *Engine) blobsInFolder(ctx context.Context) (map[string]int64, error) {
	out, err := e.run(ctx, taskSpec{Work: "list"}, nil, nil)
	if err != nil {
		return nil, err
	}
	all := map[string]int64{}
	return all, json.Unmarshal(out, &all)
}

// uniqueName returns a file name in dir that is not taken, adding " (2)" and so on.
func uniqueName(dir, name string) string {
	name = filepath.Base(strings.NewReplacer("\\", "_", "/", "_").Replace(name))
	if name == "" || name == "." || name == ".." || strings.HasPrefix(name, ".") {
		name = "book" + name
	}
	ext := filepath.Ext(name)
	stem := strings.TrimSuffix(name, ext)
	for i := 1; ; i++ {
		n := name
		if i > 1 {
			n = fmt.Sprintf("%s (%d)%s", stem, i, ext)
		}
		if _, err := os.Lstat(filepath.Join(dir, n)); os.IsNotExist(err) {
			return n
		}
	}
}
