// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"cmp"
	"context"
	"errors"
	"os"
	"path/filepath"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

// shopArchive is the path of a UCS. An installed module has no fixtures folder,
// so its test gives the folder in BIGIP_FIXTURES.
func shopArchive() string {
	return filepath.Join(cmp.Or(os.Getenv("BIGIP_FIXTURES"), "../../../../fixtures"), "tls-path/backup.ucs")
}

func TestAnEstateLoadHasAResultForEachDevice(t *testing.T) {
	made := connection(t)
	// A connection is a driver too: the library chooses the driver of the connection.
	adaptor, _ := open(t, native.Drivers{
		"east-a": {made(native.File(shopArchive()))},
		"west":   {made(native.File("no-such-file.ucs"))},
	}, native.Providers{})
	estate, err := adaptor.Estate()
	if err != nil {
		t.Fatal(err)
	}
	defer estate.Close()
	results, err := estate.Load(context.Background(), native.LoadOptions{
		Kinds: []string{"ltm/virtual", "sys/file/ssl-cert"}, Partial: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(results) != 2 || results[0].Authority != "east-a" || results[0].Err != nil || results[0].View == nil {
		t.Fatalf("got %+v", results)
	}
	if results[1].Authority != "west" || results[1].Err == nil || results[1].View != nil {
		t.Errorf("got %+v", results[1])
	}
	if refused := results[0].View.Refused(); len(refused) != 0 {
		t.Errorf("the archive refused %v", refused)
	}
}

func TestAnArchiveHasNoIdentityAndNoAccount(t *testing.T) {
	ctx := context.Background()
	_, device := open(t, native.Drivers{"east-a": {connection(t)(native.File(shopArchive()))}}, native.Providers{})
	if _, err := device.Identity(ctx); !errors.Is(err, bigip.ErrUnsupported) {
		t.Errorf("the identity gave %v", err)
	}
	if access, err := device.Access(ctx); access != nil || err != nil {
		t.Errorf("the access gave %v, %v", access, err)
	}
}

func TestTheLinksOfAnotherViewAreAnError(t *testing.T) {
	ctx := context.Background()
	_, device := open(t, native.Drivers{"east-a": {connection(t)(native.File(shopArchive()))}}, native.Providers{})
	var views [2]*native.View
	for index := range views {
		view, err := device.Load(ctx, native.LoadOptions{Kinds: []string{"ltm/virtual"}})
		if err != nil {
			t.Fatal(err)
		}
		defer view.Close()
		views[index] = view
	}
	_, err := views[0].Links(views[1].Observations()[0], "profiles", "", "")
	expectCode(t, err, "bigip.go.view")
}
