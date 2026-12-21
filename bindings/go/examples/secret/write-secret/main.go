// SPDX-License-Identifier: MIT

// Command write-secret previews or commits a protected field update.
package main

import (
	"bytes"
	"cmp"
	"context"
	"errors"
	"flag"
	"fmt"
	"io/fs"
	"log"
	"net"
	"os"
	"path/filepath"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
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

func run(ctx context.Context, component, path, field, name string, apply bool) error {
	if os.Getenv("BIGIP_JOURNAL") == "" {
		return errors.New("set BIGIP_JOURNAL to a journal directory")
	}
	authority := net.JoinHostPort(os.Getenv("BIGIP_HOST"), cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443"))
	connection, err := native.HTTPS(authority, os.Getenv("BIGIP_USERNAME"), native.TLSOptions{})
	if err != nil {
		return err
	}
	defer connection.Close()
	site, err := native.Open(ctx, native.Drivers{authority: {native.RestDriver{Connection: connection}}}, native.Providers{
		Journal: os.Getenv("BIGIP_JOURNAL"),
		Credentials: func(context.Context, string, string) ([]byte, error) {
			return []byte(os.Getenv("BIGIP_PASSWORD")), nil
		},
		Secrets: secret.ChainSecretResolver{
			secret.EnvSecretResolver{Prefix: "SHOP_"},
			DirectorySecretResolver{os.Getenv("SECRETS_DIRECTORY")},
		},
	})
	if err != nil {
		return err
	}
	defer site.Close()
	device, err := site.Device(authority)
	if err != nil {
		return err
	}
	defer device.Close()
	key, err := device.Key(component, path)
	if err != nil {
		return err
	}
	tx, err := device.Transaction("")
	if err != nil {
		return err
	}
	defer tx.Close()
	if err := tx.Secret(key, []string{field}, secret.SecretToken{Secret: name}); err != nil {
		return err
	}
	if err := tx.Load(ctx); err != nil {
		return err
	}
	preview, err := tx.Preview()
	if err != nil {
		return err
	}
	fmt.Println(string(preview.JSON()))
	if !apply {
		return nil
	}
	if err := tx.AcceptIrreversible(); err != nil {
		return err
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		return err
	}
	defer outcome.Close()
	if outcome.Committed() {
		fmt.Println("committed")
	} else {
		fmt.Println("unchanged")
	}
	return nil
}

func main() {
	log.SetFlags(0)
	apply := flag.Bool("apply", false, "accept and commit the protected field update")
	flag.Parse()
	if flag.NArg() != 4 {
		log.Fatal("usage: write-secret [-apply] COMPONENT OBJECT FIELD SECRET")
	}
	if err := run(context.Background(), flag.Arg(0), flag.Arg(1), flag.Arg(2), flag.Arg(3), *apply); err != nil {
		log.Fatal(err)
	}
}
