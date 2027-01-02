package sync

import (
	"context"
	"errors"

	"github.com/Perlsowisdom/glossa/internal/picture"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Pictures (ADR 0021, T72). The description of a picture is the `pictures` table, which travels in the change files like any
// other table; the bytes travel as blobs, exactly as a book does (blob.go): cut into pieces of at most 4 MiB (a 10 MB picture is
// three pieces and a manifest, so no file in the folder is larger than a book's piece), each compressed and encrypted with the
// folder's key, named by the SHA-256 of the picture. A picture is sent once whatever number of notes use it. A device that has
// a note naming a picture it does not have yet shows a placeholder until the next sync brings the bytes.

// pictureWork says which pictures to send, to fetch and to take out of the folder.
type pictureWork struct {
	Send    []string `json:"send"`
	Receive []string `json:"receive"`
	Collect []string `json:"collect"`
}

func (e *Engine) pictureWork(ctx context.Context, have map[string]int64) (pictureWork, error) {
	return store.Read[pictureWork](ctx, e.st, "syncbooks.pictures",
		map[string]any{"have": keys(have), "grace": e.BlobGrace.Milliseconds(), "now": e.Now().UnixMilli()})
}

// sendPictures puts into the folder every picture this device has that the folder does not.
func (e *Engine) sendPictures(ctx context.Context, res *BlobResult) error {
	if err := picture.Reconcile(ctx, e.st); err != nil {
		return err
	}
	have, err := e.blobsInFolder(ctx)
	if err != nil {
		return err
	}
	work, err := e.pictureWork(ctx, have)
	if err != nil {
		return err
	}
	for _, id := range work.Send {
		if err := ctx.Err(); err != nil {
			return err
		}
		data, ok, err := e.st.PictureData(ctx, id)
		if err != nil || !ok {
			continue
		}
		wrote, err := e.putBlobData(ctx, id, data, func(int64) {})
		switch {
		case errors.Is(err, errChanged):
			// not the bytes its name says: leave it; a sync never sends what does not match.
		case err != nil:
			if errors.Is(err, ErrFolderMissing) || errors.Is(err, context.Canceled) {
				return err
			}
			res.Failed = append(res.Failed, BlobFailure{Name: "picture " + id[:8], Error: plain(err)})
		case wrote:
			res.PicturesSent++
		}
	}
	return nil
}

// receivePictures brings the bytes of every picture a note here names (or any live picture) that this device lacks.
func (e *Engine) receivePictures(ctx context.Context, res *BlobResult) error {
	work, err := e.pictureWork(ctx, nil)
	if err != nil {
		return err
	}
	for _, id := range work.Receive {
		if err := ctx.Err(); err != nil {
			return err
		}
		data, err := e.getBlobData(ctx, id, picture.MaxBytes, func(int64) {})
		switch {
		case errors.Is(err, ErrMissingFile):
			res.PicturesWaiting++
		case err != nil:
			if errors.Is(err, ErrFolderMissing) || errors.Is(err, context.Canceled) {
				return err
			}
			res.Failed = append(res.Failed, BlobFailure{Name: "picture " + id[:8], Error: plain(err)})
		default:
			if err := e.st.PutPictureData(ctx, id, data); err != nil {
				return err
			}
			res.PicturesReceived++
		}
	}
	return nil
}

// collectPictures removes from the folder the blobs of pictures that were deleted (nothing uses them) and have stayed deleted
// for the grace period, which also lets a note that was restored from the bin on a device that was offline find its picture.
func (e *Engine) collectPictures(ctx context.Context, res *BlobResult) error {
	have, err := e.blobsInFolder(ctx)
	if err != nil {
		return err
	}
	work, err := e.pictureWork(ctx, have)
	if err != nil {
		return err
	}
	for _, id := range work.Collect {
		if err := e.removeBlob(ctx, id); err != nil {
			return err
		}
		res.Collected++
	}
	return nil
}
