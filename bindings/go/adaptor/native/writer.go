// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/seal"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// TmshWriter changes a device through tmsh. It is the raw layer: it has no
// preview, journal or outcome. It sends each change one time. It does not read
// the objects before or after, and it does not save the configuration. To save
// it, run tmsh.TmshSave with the component sys config.
//
// If the device did not confirm a change, the error is a [tmsh.TmshError]. If a
// secret is not available, it is a [secret.SecretError], and the writer sent
// nothing.
type TmshWriter struct {
	driver TmshDriver
	// A resolver can hold the values of secrets, which fmt must not show.
	providers *seal.Sealed[Providers]
	// Limit is the longest time for one change. If it is zero, it is 30 seconds.
	// Over iControl REST, a request also has the limit of its connection. If the
	// context of a call ends before that, the delivery of the error says if the
	// device can have the change.
	Limit time.Duration
}

// Writer returns a writer for the device of the driver. It does not open a
// connection. The resolver of the providers gets the value of each secret.
func (driver TmshDriver) Writer(providers Providers) TmshWriter {
	return TmshWriter{driver: driver, providers: seal.New(providers)}
}

// Run runs one command, and returns the text that tmsh wrote.
func (writer TmshWriter) Run(ctx context.Context, command tmsh.TmshCommand) (string, error) {
	return writer.change(ctx, struct {
		Action  string           `json:"action"`
		Command tmsh.TmshCommand `json:"command"`
	}{"run", command}, command)
}

// Transaction runs commands in one transaction. Each one must create, modify or
// delete one object. If the device refuses it, nothing changed.
func (writer TmshWriter) Transaction(ctx context.Context, mode tmsh.TmshMode, commands ...tmsh.TmshCommand) error {
	_, err := writer.change(ctx, struct {
		Action   string             `json:"action"`
		Commands []tmsh.TmshCommand `json:"commands"`
		Mode     tmsh.TmshMode      `json:"mode"`
	}{"transaction", append([]tmsh.TmshCommand{}, commands...), mode}, commands...)
	return err
}

// Merge merges configuration text, such as the stanzas of an SCF. This is the way
// to send an iRule. Do not send a secret over iControl REST: the process list of
// the device shows the text for a short time.
func (writer TmshWriter) Merge(ctx context.Context, mode tmsh.TmshMode, configuration string) error {
	_, err := writer.change(ctx, struct {
		Action        string        `json:"action"`
		Configuration string        `json:"configuration"`
		Mode          tmsh.TmshMode `json:"mode"`
	}{"merge", configuration, mode})
	return err
}

// Edit changes the text of one object, as the edit command of tmsh does. The
// function gets the text without the default values, and returns the new text. If
// the text is the same, Edit sends nothing and returns false.
//
// A merge does not remove a member of a list. Another user can change the object
// between the read and the merge.
func (writer TmshWriter) Edit(ctx context.Context, mode tmsh.TmshMode, component, name string, edit func(string) (string, error)) (bool, error) {
	if name == "" {
		return false, &tmsh.TmshError{Delivery: tmsh.TmshNotSent, Err: errors.New("an edit needs the name of an object")}
	}
	current, err := writer.driver.Read(ctx, writer.providers.Get(), tmsh.TmshQuery{Component: component, Name: name, WithoutDefaults: true})
	if err != nil {
		return false, &tmsh.TmshError{Delivery: tmsh.TmshNotSent, Err: err}
	}
	text, err := edit(current.Text)
	if err != nil || text == current.Text {
		return false, err
	}
	return true, writer.Merge(ctx, mode, text)
}

type tmshSecret struct {
	Token secret.SecretToken `json:"token"`
	Value secretText         `json:"value"`
}

// secretText is text in JSON, without a copy to a string.
type secretText []byte

func (text secretText) MarshalText() ([]byte, error) { return text, nil }

func (writer TmshWriter) change(ctx context.Context, change any, commands ...tmsh.TmshCommand) (string, error) {
	if err := ctx.Err(); err != nil {
		return "", &tmsh.TmshError{Delivery: tmsh.TmshNotSent, Err: err}
	}
	providers := writer.providers.Get()
	var tokens []secret.SecretToken
	for _, command := range commands {
		tokens = tmshTokens(tokens, command.Arguments)
	}
	var secrets []tmshSecret
	defer func() {
		for _, secret := range secrets {
			clear(secret.Value)
		}
	}()
	for _, token := range tokens {
		if providers.Secrets == nil {
			return "", &secret.SecretError{Reason: secret.SecretNoResolver,
				Message: fmt.Sprintf("%s needs providers with a secret resolver", token)}
		}
		lookup := secret.SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}
		value, err := secret.Resolve(ctx, providers.Secrets, lookup, token)
		if err != nil {
			return "", err
		}
		secrets = append(secrets, tmshSecret{token, value.Bytes()})
	}
	input := struct {
		Change  any          `json:"change"`
		Limit   float64      `json:"limit_seconds,omitempty"`
		Secrets []tmshSecret `json:"secrets,omitempty"`
	}{change, writer.Limit.Seconds(), secrets}
	var result struct {
		Output string `json:"output"`
	}
	handed, err := attempt(ctx, writer.driver, providers, "tmsh_change", input, &result)
	return result.Output, tmshFailure(handed, err)
}

// tmshTokens adds the secrets in the arguments, each one time.
func tmshTokens(tokens []secret.SecretToken, arguments tmsh.TmshArguments) []secret.SecretToken {
	for _, argument := range arguments {
		switch argument := argument.(type) {
		case secret.SecretToken:
			if !slices.Contains(tokens, argument) {
				tokens = append(tokens, argument)
			}
		case tmsh.TmshArguments:
			tokens = tmshTokens(tokens, argument)
		}
	}
	return tokens
}

// tmshFailure adds the delivery to an error that has none. After the library got
// the request, only the library knows that the device did not get the change.
func tmshFailure(handed bool, err error) error {
	var known *tmsh.TmshError
	if err == nil || errors.As(err, &known) {
		return err
	}
	delivery := tmsh.TmshMaybeDelivered
	var waited *WaitError
	var problem *bigip.Error
	switch {
	case !handed:
		delivery = tmsh.TmshNotSent
	case errors.As(err, &waited):
		delivery = tmshDelivery(waited.Delivery)
	case errors.As(err, &problem):
		delivery = tmshDelivery(problem.Delivery)
	}
	return &tmsh.TmshError{Delivery: delivery, Err: err}
}

func tmshDelivery(delivery string) tmsh.TmshDelivery {
	switch delivery {
	case "not-sent":
		return tmsh.TmshNotSent
	case "answered":
		return tmsh.TmshAnswered
	}
	return tmsh.TmshMaybeDelivered
}
