// SPDX-License-Identifier: MIT

// Command secrets checks that an agent can supply the secrets of a plan.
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

// mountedFile reads a secret that another program, such as Vault Agent, writes
// to a file.
func mountedFile(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
	value, err := os.ReadFile(filepath.Join(lookup.Settings["directory"], lookup.Location))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, secret.ErrSecretNotFound
	}
	return bytes.TrimSuffix(value, []byte("\n")), err
}

func run(ctx context.Context, mapPath, manifestPath string) error {
	text, err := os.ReadFile(mapPath)
	if err != nil {
		return err
	}
	client := bigip.Client{}
	secrets, err := secret.ParseSecretMap(ctx, client, string(text))
	if err != nil {
		return err
	}
	agent := secret.SecretAgent{Map: secrets, Resolvers: map[string]secret.SecretResolver{
		"file": secret.SecretResolverFunc(mountedFile),
	}}

	data, err := os.ReadFile(manifestPath)
	if err != nil {
		return err
	}
	var manifest estate.Manifest
	if err := json.Unmarshal(data, &manifest); err != nil {
		return err
	}
	needed, err := estate.EstateSecrets(ctx, client, manifest)
	if err != nil {
		return err
	}
	for authority, tokens := range needed {
		for _, token := range tokens {
			value, err := agent.Get(ctx, manifest.Application, token)
			var refused *secret.SecretError
			if errors.As(err, &refused) {
				fmt.Println(authority, token, refused.Reason)
				continue
			} else if err != nil {
				return err
			}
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
