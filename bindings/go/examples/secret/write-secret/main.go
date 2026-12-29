// SPDX-License-Identifier: MIT

// Command write-secret writes a secret to a field of an object.
//
// Without -apply, the program shows a preview and changes nothing. With -apply, it writes to
// the device. BIG-IP does not show a secret, thus the library cannot restore the old value.
// Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_JOURNAL, then run:
//
//	go run ./secret/write-secret ltm/monitor/http /Common/shop password monitor-password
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

// DirectorySecretResolver is a resolver for secrets that another program, such as Vault Agent,
// writes to files.
type DirectorySecretResolver struct{ Directory string }

func (resolver DirectorySecretResolver) Resolve(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
	value, err := os.ReadFile(filepath.Join(resolver.Directory, lookup.Location))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, secret.ErrSecretNotFound
	}
	return bytes.TrimSuffix(value, []byte("\n")), err
}

func run(ctx context.Context, component, path, field, name string, apply bool) error {
	// The journal keeps the state of each change. After a crash, the library reads it to
	// complete the change or to stop it.
	if os.Getenv("BIGIP_JOURNAL") == "" {
		return errors.New("set BIGIP_JOURNAL to a journal directory")
	}
	authority := net.JoinHostPort(os.Getenv("BIGIP_HOST"), cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443"))

	// The empty options verify the certificate of the device with the authorities of this
	// computer.
	connection, err := native.HTTPS(authority, os.Getenv("BIGIP_USERNAME"), native.TLSOptions{})
	if err != nil {
		return err
	}
	defer connection.Close()
	site, err := native.Open(ctx, native.Drivers{authority: {native.RestDriver{Connection: connection}}}, native.Providers{
		Journal: os.Getenv("BIGIP_JOURNAL"),

		// The library asks for the password only when it logs in.
		Credentials: func(context.Context, string, string) ([]byte, error) {
			return []byte(os.Getenv("BIGIP_PASSWORD")), nil
		},

		// The first resolver that has the secret gives it: the environment, then the directory.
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

	// Start a change. An empty request identifier tells the library to make one.
	tx, err := device.Transaction("")
	if err != nil {
		return err
	}
	defer tx.Close()

	// The change has only the name of the secret. The driver gets the value just before it
	// writes.
	if err := tx.Secret(key, []string{field}, secret.SecretToken{Secret: name}); err != nil {
		return err
	}

	// Read the object, to know its state before the change.
	if err := tx.Load(ctx); err != nil {
		return err
	}

	// Show the preview. It has the name of the secret, and never the value.
	preview, err := tx.Preview()
	if err != nil {
		return err
	}
	fmt.Println(string(preview.JSON()))
	if !apply {
		return nil
	}

	// Accept that nothing can restore the old secret. Without this step, the commit fails.
	if err := tx.AcceptIrreversible(); err != nil {
		return err
	}

	// Write to the device, and wait for the result.
	outcome, err := tx.Commit(ctx)
	if err != nil {
		return err
	}
	defer outcome.Close()

	// A result that is not committed means that the device had nothing to change.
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
