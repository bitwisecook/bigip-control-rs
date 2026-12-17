// SPDX-License-Identifier: MIT

// Command write-secret writes a secret to one field of an object, and makes sure
// that the device encrypted it.
package main

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io/fs"
	"log"
	"os"
	"path/filepath"
	"strconv"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// DirectorySecretResolver is a resolver for secrets that another program, such
// as Vault Agent, writes to files.
type DirectorySecretResolver struct{ Directory string }

func (resolver DirectorySecretResolver) Resolve(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
	value, err := os.ReadFile(filepath.Join(resolver.Directory, lookup.Location))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, secret.ErrSecretNotFound
	}
	return bytes.TrimSuffix(value, []byte("\n")), err
}

func run(ctx context.Context, component, path, field, name string) error {
	host := os.Getenv("BIGIP_HOST")
	driver := transport.REST(host, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD"))
	if setting := os.Getenv("BIGIP_REST_PORT"); setting != "" {
		port, err := strconv.ParseUint(setting, 10, 16)
		if err != nil {
			return err
		}
		driver.Port = uint16(port)
	}
	verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
	driver.VerifyTLS = &verify
	// The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that
	// name.
	driver.Secrets = secret.ChainSecretResolver{
		secret.EnvSecretResolver{Prefix: "SHOP_"},
		DirectorySecretResolver{os.Getenv("SECRETS_DIRECTORY")},
	}
	state, err := adaptor.New((bigip.Client{}), "site", driver).
		WriteSecret(ctx, component, path, field, secret.SecretToken{Secret: name})
	if err != nil {
		return err
	}
	fmt.Printf("%s of %s %s: %s\n", field, component, path, state)
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 5 {
		log.Fatal("usage: write-secret COMPONENT OBJECT FIELD SECRET")
	}
	err := run(context.Background(), os.Args[1], os.Args[2], os.Args[3], os.Args[4])
	var failed *secret.SecretError
	if errors.As(err, &failed) {
		log.Fatalf("%s: %v", failed.Reason, failed)
	} else if err != nil {
		log.Fatal(err)
	}
}
