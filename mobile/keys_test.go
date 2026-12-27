package mobile

import (
	"errors"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

type fakeKeys map[string]string

func (f fakeKeys) Get(name string) (string, error) { return f[name], nil }
func (f fakeKeys) Set(name, value string) error    { f[name] = value; return nil }
func (f fakeKeys) Delete(name string) error        { delete(f, name); return nil }

func TestPhoneKeysSayNotFound(t *testing.T) {
	s := secretStore(fakeKeys{})
	if _, err := s.Get("a"); !errors.Is(err, secrets.ErrNotFound) {
		t.Fatalf("missing key: %v", err)
	}
	if err := s.Set("a", "v"); err != nil {
		t.Fatal(err)
	}
	if v, err := s.Get("a"); err != nil || v != "v" {
		t.Fatalf("Get: %q, %v", v, err)
	}
}
