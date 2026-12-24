// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

func TestArchiveDriverOptionsValidateInputs(t *testing.T) {
	file := connection(t)(native.Bytes("fixture.scf", nil))
	driver := native.ArchiveDriver{Connection: file}
	for _, test := range []struct {
		options native.ArchiveOptions
		code    string
	}{
		{native.ArchiveOptions{Format: "zip"}, "bigip.archive.format"},
		{native.ArchiveOptions{Passphrase: &secret.SecretToken{}}, "bigip.c.argument"},
	} {
		adaptor, err := native.Open(context.Background(), native.Drivers{
			"east-a": {driver.WithOptions(test.options)},
		}, native.Providers{})
		if adaptor != nil {
			adaptor.Close()
		}
		expectCode(t, err, test.code)
	}
}

func TestArchiveDriverOptionsResolveProtectedInputOnlyOnEncryptedRead(t *testing.T) {
	fixtures := os.Getenv("BIGIP_ARCHIVE_FIXTURES")
	if fixtures == "" {
		fixtures = "../../../../../bigip-archive-rs/fixtures"
		if _, err := os.Stat(fixtures); os.IsNotExist(err) {
			t.Skip("the pinned archive fixture directory is absent")
		}
	}
	read := func(name string) []byte {
		t.Helper()
		value, err := os.ReadFile(filepath.Join(fixtures, name))
		if err != nil {
			t.Fatal(err)
		}
		return value
	}
	passphrase := read("sample.passphrase")
	defer clear(passphrase)
	encrypted := read("sample-encrypted.ucs")
	token := secret.SecretToken{Secret: "archive-passphrase", Version: "v1"}
	plainFile := connection(t)(native.File(filepath.Join(fixtures, "sample.ucs")))
	encryptedFile := connection(t)(native.File(filepath.Join(fixtures, "sample-encrypted.ucs")))
	encryptedBytes := connection(t)(native.Bytes("snapshot", encrypted))
	plain := native.ArchiveDriver{Connection: plainFile}
	file := native.ArchiveDriver{Connection: encryptedFile}
	memory := native.ArchiveDriver{Connection: encryptedBytes}
	configured := native.ArchiveOptions{Format: "ucs", Passphrase: &token}
	drivers := native.Drivers{
		"east-a": {plain},
		"plain":  {plain.WithOptions(configured)},
		"file":   {file.WithOptions(configured)},
		"bytes":  {memory.WithOptions(native.ArchiveOptions{Passphrase: &token})},
		"later":  {file.WithOptions(configured)},
		"wrong":  {file.WithOptions(native.ArchiveOptions{Format: "qkview", Passphrase: &token})},
	}
	token.Secret = "changed-after-configuration"
	var calls atomic.Int32
	var deny atomic.Bool
	const privateError = "private resolver diagnostic"
	resolver := secret.SecretResolverFunc(func(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
		calls.Add(1)
		if lookup.Location != "archive-passphrase" || lookup.Version != "v1" || deny.Load() {
			return nil, errors.New(privateError)
		}
		return bytes.Clone(passphrase), nil
	})
	adaptor, _ := open(t, drivers, native.Providers{Secrets: resolver})
	load := func(authority string) (*native.View, error) {
		t.Helper()
		device, err := adaptor.Device(authority)
		if err != nil {
			t.Fatal(err)
		}
		defer device.Close()
		poolKey := key(t, device, "ltm/pool", "/Common/web_pool")
		view, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
		if err == nil {
			if pool, ok := view.Get(poolKey); !ok || pool.Presence() != native.Present {
				view.Close()
				t.Fatalf("%s: expected the fixture pool", authority)
			}
		}
		return view, err
	}
	for _, authority := range []string{"east-a", "plain"} {
		view, err := load(authority)
		if err != nil {
			t.Fatal(err)
		}
		view.Close()
	}
	_, err := load("wrong")
	expectCode(t, err, "bigip.archive.format")
	if calls.Load() != 0 {
		t.Fatal("opening, plain reads or format mismatch resolved a token")
	}

	for _, authority := range []string{"file", "bytes", "file"} {
		view, err := load(authority)
		if err != nil {
			t.Fatal(err)
		}
		view.Close()
	}
	if calls.Load() != 2 {
		t.Fatalf("expected one protected lookup per archive, got %d", calls.Load())
	}
	deny.Store(true)
	_, err = load("later")
	problem := expectCode(t, err, "bigip.archive.decrypt")
	if strings.Contains(string(problem.Record), privateError) || errors.Unwrap(problem) != nil || calls.Load() != 3 {
		t.Fatal("resolver denial was not redacted or did not settle once")
	}
}
