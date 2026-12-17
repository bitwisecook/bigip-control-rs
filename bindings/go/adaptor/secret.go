// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor

import (
	"context"
	"errors"
	"fmt"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// WriteSecret writes a secret to one field of an object that exists. The
// component is, for example, ltm monitor http, and the path is the full path of
// the object.
//
// Only the driver gets the value, from its Secrets. This then reads the field
// again, and makes sure that the device encrypted the value. It does not save
// the configuration.
//
// If the value is not available or is not on the device, the error is a
// [secret.SecretError]. If ctx ends before the result, the device possibly has
// the value. Read the object before you write again.
func (adaptor Adaptor) WriteSecret(ctx context.Context, component, path, field string, token secret.SecretToken) (secret.SecretState, error) {
	if adaptor.settings().Kind == transport.ArchiveDriver {
		return "", errors.New("an archive cannot be changed")
	}
	if adaptor.secrets == nil {
		return "", &secret.SecretError{Reason: secret.SecretNoResolver,
			Message: fmt.Sprintf("%s needs a driver with a secret resolver", token)}
	}
	lookup := secret.SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}
	value, err := secret.Resolve(ctx, *adaptor.secrets, lookup, token)
	if err != nil {
		return "", err
	}
	defer value.Clear()
	type target struct {
		Component string `json:"component"`
		Object    string `json:"object"`
		Field     string `json:"field"`
	}
	input := struct {
		Driver transport.ReadDriver `json:"driver"`
		Target target               `json:"target"`
		Token  secret.SecretToken   `json:"token"`
		Value  secretText           `json:"value"`
	}{adaptor.settings(), target{component, path, field}, token, value.Bytes()}
	var result struct {
		State secret.SecretState `json:"state"`
	}
	err = adaptor.invoke(ctx, "secret_write", input, &result)
	return result.State, err
}

// secretText is text in JSON, without a copy to a string.
type secretText []byte

func (text secretText) MarshalText() ([]byte, error) { return text, nil }
