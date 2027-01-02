package sync

import (
	"crypto/rand"
	"encoding/json"
	"fmt"
	"unicode/utf8"
)

// KDFParams are the Argon2id cost settings. They are stored in the folder next to the salt, so a
// later version can raise them.
type KDFParams struct {
	Time      uint32 `json:"time"`
	MemoryKiB uint32 `json:"memory_kib"`
	Threads   uint8  `json:"threads"`
}

// DefaultKDF is what Glossa uses: 3 passes over 128 MiB on 4 lanes, about a second on a current laptop.
var DefaultKDF = KDFParams{Time: 3, MemoryKiB: 128 * 1024, Threads: 4}

// Limits on parameters read from a folder, so a tampered key file cannot make Glossa use no
// memory at all or all of it.
const (
	minKDFMemoryKiB = 8 * 1024
	maxKDFMemoryKiB = 1024 * 1024
	maxKDFTime      = 20
	maxKDFThreads   = 16
)

func (p KDFParams) valid() error {
	if p.Time < 1 || p.Time > maxKDFTime || p.Threads < 1 || p.Threads > maxKDFThreads ||
		p.MemoryKiB < minKDFMemoryKiB || p.MemoryKiB > maxKDFMemoryKiB {
		return fmt.Errorf("%w: the key settings are out of range", ErrCorrupt)
	}
	return nil
}

// MinPasswordLength is the shortest password accepted, in characters.
const MinPasswordLength = 10

// CheckPassword refuses a password that is too short.
func CheckPassword(password string) error {
	if utf8.RuneCountInString(password) < MinPasswordLength {
		return fmt.Errorf("%w: use at least %d characters", ErrWeakPassword, MinPasswordLength)
	}
	return nil
}

// File kinds, part of every file's header and authenticated with it.
const (
	kindChange   = 'C'
	kindSnapshot = 'S'
	kindKeyCheck = 'K'
	kindJoin     = 'J' // a device's "I have joined" marker
)

const (
	formatVersion = 1
	headerLen     = 6 // "GLSY", version, kind
	keySize       = 32
	nonceSize     = 24
)

// The sealing itself is in the Rust core (core/src/sealed.rs).

func deriveKey(password string, salt []byte, p KDFParams) []byte {
	key, ok := coreDeriveKey([]byte(password), salt, p.Time, p.MemoryKiB, uint32(p.Threads))
	if !ok {
		// Settings are checked before they get here, so only memory can be the trouble.
		panic("sync: could not derive a key")
	}
	return key
}

// seal compresses and encrypts plaintext. The header, the device and the sequence number are
// authenticated, so a file cannot be renamed, moved to another device's folder or given another
// kind without being refused.
func seal(key []byte, kind byte, device string, seq uint64, plaintext []byte) ([]byte, error) {
	if len(key) != keySize {
		return nil, fmt.Errorf("sync: a key is %d bytes", keySize)
	}
	nonce := make([]byte, nonceSize)
	if _, err := rand.Read(nonce); err != nil {
		return nil, err
	}
	return coreSeal(key, nonce, kind, device, seq, plaintext)
}

// open reverses seal. Any failure, from a short file to a changed byte, is ErrCorrupt.
func open(key, data []byte, kind byte, device string, seq uint64) ([]byte, error) {
	if len(key) != keySize {
		return nil, fmt.Errorf("sync: a key is %d bytes", keySize)
	}
	out, refused := coreOpen(key, data, kind, device, seq)
	if refused == 0 {
		return out, nil
	}
	return nil, refusedError(refused)
}

// refusedError is why the core would not open a file.
func refusedError(refused uint32) error {
	switch refused {
	case 1:
		return fmt.Errorf("%w: it is too short", ErrCorrupt)
	case 2:
		return fmt.Errorf("%w: it is not a OpenGlossa sync file", ErrCorrupt)
	case 3:
		return ErrNewerVersion
	case 4:
		return fmt.Errorf("%w: unknown format", ErrCorrupt)
	}
	return ErrCorrupt
}

// keyDoc is key.json, the one unencrypted file: the salt and cost settings the key is derived with,
// and a small encrypted value that tells a right password from a wrong one.
type keyDoc struct {
	Format  int       `json:"format"`
	KDF     string    `json:"kdf"`
	Params  KDFParams `json:"params"`
	Salt    []byte    `json:"salt"`
	Created int64     `json:"created"`
	Check   []byte    `json:"check"`
	// Open is set only for a copy made without a password: the random secret the key is derived from, kept beside the
	// files. Whoever can read the place the copy is kept can then read the copy (ADR 0013).
	Open string `json:"open,omitempty"`
}

const keyCheckText = "glossa sync: password ok"

func newKeyDoc(password string, p KDFParams, created int64) (keyDoc, error) {
	salt := make([]byte, 16)
	if _, err := rand.Read(salt); err != nil {
		return keyDoc{}, err
	}
	key := deriveKey(password, salt, p)
	check, err := seal(key, kindKeyCheck, "", 0, []byte(keyCheckText))
	if err != nil {
		return keyDoc{}, err
	}
	return keyDoc{Format: formatVersion, KDF: "argon2id", Params: p, Salt: salt, Created: created, Check: check}, nil
}

// keyFrom derives the key from a password and checks it against the folder's key file.
func keyFrom(raw []byte, password string) ([]byte, error) {
	var d keyDoc
	if err := json.Unmarshal(raw, &d); err != nil || d.KDF != "argon2id" || len(d.Salt) < 8 {
		return nil, fmt.Errorf("%w: the key file is not readable", ErrCorrupt)
	}
	if d.Format > formatVersion {
		return nil, ErrNewerVersion
	}
	if err := d.Params.valid(); err != nil {
		return nil, err
	}
	// A password is never swapped for the stored secret, nor the other way round: a device that has a password refuses an
	// open copy, so replacing key.json cannot quietly take the protection away.
	switch {
	case d.Open != "" && password != "":
		return nil, ErrNoPassword
	case d.Open != "":
		password = d.Open
	case password == "":
		return nil, ErrPasswordNeeded
	}
	key := deriveKey(password, d.Salt, d.Params)
	text, err := open(key, d.Check, kindKeyCheck, "", 0)
	if err != nil || string(text) != keyCheckText {
		// A generated key typed back another way (lower case, no dashes) is still that key.
		if k, ok := canonicalKey(password); ok && k != password {
			return keyFrom(raw, k)
		}
		return nil, ErrWrongPassword
	}
	return key, nil
}
