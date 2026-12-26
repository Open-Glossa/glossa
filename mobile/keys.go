package mobile

import "github.com/Perlsowisdom/glossa/internal/integrations/secrets"

// Keys is the phone's secure store, such as the Android keystore. Get returns "" when nothing is stored under name,
// because an error cannot say "not found" across gomobile.
type Keys interface {
	Get(name string) (string, error)
	Set(name, value string) error
	Delete(name string) error
}

// secretStore is Keys as the core's keychain. A nil Keys keeps secrets in memory only.
func secretStore(keys Keys) secrets.Store {
	if keys == nil {
		return secrets.NewMemory()
	}
	return phoneKeys{keys}
}

type phoneKeys struct{ Keys }

func (p phoneKeys) Get(name string) (string, error) {
	v, err := p.Keys.Get(name)
	if err == nil && v == "" {
		return "", secrets.ErrNotFound
	}
	return v, err
}
