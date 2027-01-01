// Command glossa-keyseed is part of a trial (trial/rust-window): it saves a test secret exactly as the app does,
// for the Rust reader to find. Give it a service name other than "glossa" with GLOSSA_KEYRING_SERVICE.
package main

import (
	"log"
	"os"

	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

func main() {
	if os.Getenv(secrets.ServiceEnv) == "" {
		log.Fatal("set " + secrets.ServiceEnv + " so the real secrets are left alone")
	}
	s := secrets.OS()
	if len(os.Args) > 1 && os.Args[1] == "delete" {
		_ = s.Delete("trial.key")
		return
	}
	if err := s.Set("trial.key", "sk-test-ünï-✓ with spaces"); err != nil {
		log.Fatal(err)
	}
}
