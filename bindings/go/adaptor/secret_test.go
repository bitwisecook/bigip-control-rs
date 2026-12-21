// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor_test

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const secretSentinel = "sentinel-hunter2"

func answers(text string, err error) secret.SecretResolver {
	return secret.SecretResolverFunc(func(context.Context, secret.SecretLookup) ([]byte, error) { return []byte(text), err })
}

func TestSecretDriverIsNotShown(t *testing.T) {
	driver := transport.REST("bigip", "deploy", secretSentinel)
	driver.Secrets = secret.EnvSecretResolver{Prefix: "sentinel-prefix"}
	for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
		text := fmt.Sprintf(format, []any{driver, &driver, adaptor.ObserveInput{Driver: driver}})
		if strings.Contains(text, "sentinel") || !strings.Contains(text, "deploy") {
			t.Errorf("%s: %s", format, text)
		}
	}
	if data, err := json.Marshal(driver); err != nil || strings.Contains(string(data), "sentinel") {
		t.Errorf("%s: %v", data, err)
	}
	// JSON of a value that holds a driver, as a log or a store writes it.
	passphrase := secretSentinel
	archive := transport.ReadDriver{Kind: "archive", Path: "x.ucs", Passphrase: &passphrase}
	pointer := &driver
	for _, holder := range []any{
		adaptor.ObserveInput{Driver: driver},
		estate.ConnectedEstateInput{Drivers: map[string]transport.ReadDriver{"east": driver, "store": archive}},
		adaptor.DeclaredInput{Driver: pointer},
		[]transport.ReadDriver{archive},
	} {
		if data, err := json.Marshal(holder); err != nil || strings.Contains(string(data), "sentinel") {
			t.Errorf("%T: %s: %v", holder, data, err)
		}
	}
	// Objects stay comparable with each resolver.
	driver.Secrets = answers("", nil)
	site := adaptor.New(bigip.Client{}, "east", driver)
	first, _ := site.Pool("/Common/pool")
	second, _ := site.Pool("/Common/pool")
	if first != second {
		t.Error("the same pool is different")
	}
}

// Any value that holds an adaptor or an estate keeps the password out of fmt,
// although fmt cannot call ReadDriver.String through a field that is not
// exported.
func TestHoldersOfADriverDoNotShowThePassword(t *testing.T) {
	driver := transport.REST("bigip", "deploy", secretSentinel)
	adaptor := adaptor.New((bigip.Client{}), "east", driver)
	virtual, _ := adaptor.VirtualServer("/Common/web")
	pool, _ := adaptor.Pool("/Common/pool")
	rule, _ := adaptor.Rule("/Common/rule")
	monitor, _ := adaptor.Monitor("/Common/tcp")
	dnsPool, _ := adaptor.DNSPool("/Common/dns")
	wideIP, _ := adaptor.WideIP("/Common/www.example")
	route, _ := rest.NewRoute(bigip.Client{}, driver, "/mgmt/tm/ltm/pool")
	connected := estate.ConnectedEstateInput{Drivers: map[string]transport.ReadDriver{"east": driver}}
	writer := tmsh.NewTmshWriter(bigip.Client{}, driver)
	estate, pointerEstate := estate.New((bigip.Client{}), connected), estate.New((bigip.Client{}), &connected)
	holders := []any{
		adaptor, virtual, pool, rule, monitor, dnsPool, wideIP, route, writer, estate, pointerEstate,
		&adaptor, &virtual, &pool, &rule, &monitor, &dnsPool, &wideIP, &route, &writer, &estate,
	}
	for _, holder := range holders {
		for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
			if text := fmt.Sprintf(format, holder); strings.Contains(text, "sentinel") {
				t.Errorf("%T %s: %s", holder, format, text)
			}
		}
	}
	// The same adaptor gives equal objects.
	if again, _ := adaptor.Pool("/Common/pool"); again != pool {
		t.Error("the same pool is different")
	}
}
