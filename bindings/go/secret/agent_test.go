// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package secret_test

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"slices"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

const (
	secretSentinel = "sentinel-hunter2"
	secretMapText  = `
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
version = "3"
`
)

func secretReason(t *testing.T, err error) secret.SecretReason {
	t.Helper()
	var failed *secret.SecretError
	if !errors.As(err, &failed) {
		t.Fatalf("expected a SecretError, got %v", err)
	}
	if strings.Contains(err.Error(), "sentinel") {
		t.Error("the error has the secret")
	}
	return failed.Reason
}

func answers(text string, err error) secret.SecretResolver {
	return secret.SecretResolverFunc(func(context.Context, secret.SecretLookup) ([]byte, error) { return []byte(text), err })
}

// askDriver gets a value as WriteSecret does.
func askDriver(ctx context.Context, resolver secret.SecretResolver, token secret.SecretToken) (secret.SecretValue, error) {
	return secret.Resolve(ctx, resolver, secret.SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}, token)
}

func TestSecretAgent(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to look up secrets")
	}
	ctx := context.Background()
	client := bigip.Client{Executable: bridge}
	secrets, err := secret.ParseSecretMap(ctx, client, secretMapText)
	if err != nil {
		t.Fatal(err)
	}
	if secrets.Sources()["vault-prod"] != "vault" || !slices.Equal(secrets.Names(), []string{"checkout-probe"}) {
		t.Fatalf("sources %v, names %v", secrets.Sources(), secrets.Names())
	}
	probe := secret.SecretToken{Secret: "checkout-probe"}
	lookup, err := secrets.Lookup(ctx, "checkout", probe)
	if err != nil || lookup.Location != "kv/shop/probe#password" || lookup.Version != "3" ||
		lookup.Settings["address"] != "https://vault.shop.example:8200" {
		t.Fatalf("lookup %+v: %v", lookup, err)
	}

	reason := func(err error) secret.SecretReason { return secretReason(t, err) }
	if _, err := secrets.Lookup(ctx, "bank", probe); reason(err) != secret.SecretNotAllowed {
		t.Error(err)
	}
	for _, text := range []string{"token = " + secretSentinel, secretMapText + `password = "` + secretSentinel + `"`} {
		_, err := secret.ParseSecretMap(ctx, client, text)
		var rejected *bigip.APIError
		if !errors.As(err, &rejected) || rejected.Code != "invalid_request" || strings.Contains(err.Error(), secretSentinel) {
			t.Errorf("unexpected error %v", err)
		}
	}

	answer := func(text string, failure error) secret.SecretAgent {
		return secret.SecretAgent{Map: secrets, Resolvers: map[string]secret.SecretResolver{"vault": answers(text, failure)}}
	}
	if err := answer(secretSentinel, nil).Check(ctx, "checkout", probe); err != nil {
		t.Fatal(err)
	}
	value, err := answer(secretSentinel, nil).Get(ctx, "checkout", probe)
	if err != nil || string(value.Bytes()) != secretSentinel {
		t.Fatal(err)
	}
	failure := errors.New(secretSentinel)
	err = answer("", failure).Check(ctx, "checkout", probe)
	if reason(err) != secret.SecretResolverFailed || !errors.Is(err, failure) {
		t.Error(err)
	}
	if err := answer("", secret.ErrSecretNotFound).Check(ctx, "checkout", probe); reason(err) != secret.SecretNotFound {
		t.Error(err)
	}
	for _, text := range []string{"", "$M$" + secretSentinel, "\xff"} {
		if err := answer(text, nil).Check(ctx, "checkout", probe); reason(err) != secret.SecretInvalidValue {
			t.Error(err)
		}
	}
	if err := (secret.SecretAgent{Map: secrets}).Check(ctx, "checkout", probe); reason(err) != secret.SecretNoResolver {
		t.Error(err)
	}

	// The agent is also the resolver of a driver, and its errors keep their reasons.
	echo := secret.SecretAgent{Map: secrets, Resolvers: map[string]secret.SecretResolver{"vault": secret.SecretResolverFunc(
		func(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
			return []byte(lookup.Location + " " + lookup.Version + " " + lookup.Application), nil
		})}}
	for token, expected := range map[secret.SecretToken]string{
		probe: "kv/shop/probe#password 3 checkout",
		{Secret: "kv/shop/other", Source: "vault-prod", Version: "4"}: "kv/shop/other 4 checkout",
	} {
		value, err := askDriver(ctx, echo.ForApplication("checkout"), token)
		if err != nil || string(value.Bytes()) != expected {
			t.Errorf("%s: %s %v", token, value.Bytes(), err)
		}
	}
	if _, err := askDriver(ctx, echo.ForApplication("bank"), probe); reason(err) != secret.SecretNotAllowed {
		t.Error(err)
	}
	chain := secret.ChainSecretResolver{answer("", secret.ErrSecretNotFound).ForApplication("checkout"), answers("last", nil)}
	if value, err := askDriver(ctx, chain, probe); err != nil || string(value.Bytes()) != "last" {
		t.Errorf("%s: %v", value.Bytes(), err)
	}

	data, err := os.ReadFile("../../../fixtures/estate/checkout-rehearsal.json")
	if err != nil {
		t.Fatal(err)
	}
	var fixture estate.FixtureBackend
	if err := json.Unmarshal(data, &fixture); err != nil {
		t.Fatal(err)
	}
	for index := range fixture.Manifest.Objects {
		if object := &fixture.Manifest.Objects[index]; object.ID.Kind == model.VirtualKind {
			object.Desired, _ = json.Marshal(map[string]any{"password": secret.SecretToken{Secret: "other"}})
		}
	}
	needed, err := estate.New(client, fixture).Secrets(ctx)
	if err != nil || !slices.Equal(needed["east"], []secret.SecretToken{{Secret: "other"}}) {
		t.Fatalf("secrets %v: %v", needed, err)
	}
	check, err := estate.New(client, fixture).Check(ctx)
	if err != nil || !check.Ready {
		t.Fatalf("check %+v: %v", check, err)
	}
	fixture.Agents = map[string]*secret.SecretMap{"east": secrets}
	check, err = estate.New(client, fixture).Check(ctx)
	if err != nil || check.Ready || !strings.Contains(check.Blockers[0].Reason, "the secret map has no secret other") {
		t.Fatalf("check %+v: %v", check, err)
	}
}
