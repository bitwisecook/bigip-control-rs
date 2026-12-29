// SPDX-License-Identifier: MIT

// Command secrets makes sure that an agent can supply the secrets of a manifest.
//
// The program reads two files, and does not connect to a device. It never shows the value of
// a secret, only its length.
//
//	go run ./secret/secrets agent.toml manifest.json
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"log"
	"os"
	"path/filepath"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// mountedFile reads a secret that another program, such as Vault Agent, writes to a file.
func mountedFile(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
	value, err := os.ReadFile(filepath.Join(lookup.Settings["directory"], lookup.Location))

	// This error tells the library that the secret does not exist. Another error tells that the
	// read failed.
	if errors.Is(err, fs.ErrNotExist) {
		return nil, secret.ErrSecretNotFound
	}

	// Many programs add a line end to the file. It is not a part of the secret.
	return bytes.TrimSuffix(value, []byte("\n")), err
}

func run(ctx context.Context, mapPath, manifestPath string) error {
	// The map tells where each secret is. It has no values, thus it can be in version control.
	text, err := os.ReadFile(mapPath)
	if err != nil {
		return err
	}
	client := bigip.Client{}
	secrets, err := secret.ParseSecretMap(ctx, client, string(text))
	if err != nil {
		return err
	}

	// The agent uses the resolver file for each entry of the map that names it.
	agent := secret.SecretAgent{Map: secrets, Resolvers: map[string]secret.SecretResolver{
		"file": secret.SecretResolverFunc(mountedFile),
	}}

	// The manifest has only the names of the secrets, and not their values.
	data, err := os.ReadFile(manifestPath)
	if err != nil {
		return err
	}
	var manifest estate.Manifest
	if err := json.Unmarshal(data, &manifest); err != nil {
		return err
	}

	// List the secrets that the manifest needs, for each device.
	needed, err := estate.EstateSecrets(ctx, client, manifest)
	if err != nil {
		return err
	}
	for authority, tokens := range needed {
		for _, token := range tokens {
			value, err := agent.Get(ctx, manifest.Application, token)

			// The agent refused this secret, for example because the map does not have it. Show the
			// reason, and continue with the next one.
			var refused *secret.SecretError
			if errors.As(err, &refused) {
				fmt.Println(authority, token, refused.Reason)
				continue
			} else if err != nil {
				return err
			}

			// Show only the length. Then overwrite the value in memory.
			fmt.Println(authority, token, len(value.Bytes()), "bytes")
			value.Clear()
		}
	}
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: secrets agent.toml manifest.json")
	}
	if err := run(context.Background(), os.Args[1], os.Args[2]); err != nil {
		log.Fatal(err)
	}
}
