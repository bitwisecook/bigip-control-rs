// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip_test

import (
	"encoding/json"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const secretSentinel = "sentinel-hunter2"

// TestOnlyTheRequestHoldsTheSecretsOfADriver is the part of
// TestSecretDriverIsNotShown that needs the request to the library.
func TestOnlyTheRequestHoldsTheSecretsOfADriver(t *testing.T) {
	driver := transport.REST("bigip", "deploy", secretSentinel)
	passphrase := secretSentinel
	archive := transport.ReadDriver{Kind: "archive", Path: "x.ucs", Passphrase: &passphrase}
	request, err := bigip.EncodeRequest("check", estate.ConnectedEstateInput{
		Drivers: map[string]transport.ReadDriver{"east": driver, "store": archive},
	})
	if err != nil {
		t.Fatal(err)
	}
	var decoded struct {
		Input estate.ConnectedEstateInput `json:"input"`
	}
	if err := json.Unmarshal(request, &decoded); err != nil ||
		decoded.Input.Drivers["east"].Password != secretSentinel ||
		*decoded.Input.Drivers["store"].Passphrase != secretSentinel {
		t.Errorf("the request lost a credential: %v", err)
	}
}
