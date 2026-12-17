// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package tmsh is the tmsh driver. [Read] reads any component of tmsh, and a
// [TmshWriter] changes a device through it. The driver can use SSH, iControl
// REST or your transport, but not an archive.
package tmsh

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os/exec"
	"slices"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/seal"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// TmshArgument is a part of a tmsh request after the component and the name. It
// is a [TmshWord], a [TmshArguments] or a [secret.SecretToken]. A token is the
// place for a secret, after an option such as password. Only SSH permits it.
type TmshArgument interface{ IsTmshArgument(wire.Sealed) }

// TmshWord is a name, an option or a value. The library puts the necessary
// quotes around it, so a word is always one value.
type TmshWord string

// TmshArguments are the arguments of a request. As an argument in other
// arguments, they are a list or a group of settings, which tmsh has in braces.
type TmshArguments []TmshArgument

// IsTmshArgument makes a word an argument.
func (TmshWord) IsTmshArgument(wire.Sealed) {}

// IsTmshArgument makes arguments an argument.
func (TmshArguments) IsTmshArgument(wire.Sealed) {}

// MarshalJSON writes an empty list for nil.
func (arguments TmshArguments) MarshalJSON() ([]byte, error) {
	return json.Marshal(append([]TmshArgument{}, arguments...))
}

// TmshWords returns arguments that are all words.
func TmshWords(words ...string) TmshArguments {
	arguments := make(TmshArguments, len(words))
	for index, word := range words {
		arguments[index] = TmshWord(word)
	}
	return arguments
}

// TmshAction is what a query reads.
type TmshAction string

const (
	// TmshList reads configuration. Without arguments, the output has all
	// properties.
	TmshList TmshAction = "list"
	// TmshShow reads the state or the statistics, with exact numbers.
	TmshShow TmshAction = "show"
	// TmshHelp reads the manual page.
	TmshHelp TmshAction = "help"
)

// TmshQuery reads one component. Without a Name and a Pattern, it reads the
// objects in all folders.
type TmshQuery struct {
	// Action is TmshList if it is empty.
	Action TmshAction `json:"action"`
	// Component is for example ltm pool, a module such as ltm, or / for all
	// modules.
	Component string `json:"component"`
	// Folder selects the objects in one folder and in the folders below it.
	Folder string `json:"folder,omitempty"`
	// Name selects one object. The library refuses a pattern here.
	Name string `json:"name,omitempty"`
	// Pattern selects the objects with a name that agrees, such as /Common/web*.
	Pattern string `json:"pattern,omitempty"`
	// Arguments are for example names of properties.
	Arguments TmshArguments `json:"arguments,omitempty"`
	// WithoutDefaults leaves out each setting that has its default value, as a
	// saved configuration does.
	WithoutDefaults bool `json:"without_defaults,omitempty"`
}

// MarshalJSON writes the request for the library.
func (query TmshQuery) MarshalJSON() ([]byte, error) {
	type fields TmshQuery
	query.Action = cmp.Or(query.Action, TmshList)
	return json.Marshal(fields(query))
}

// TmshVerb is the first word of a command. The device decides if a component
// accepts it.
type TmshVerb string

const (
	TmshCopy       TmshVerb = "cp"
	TmshCreate     TmshVerb = "create"
	TmshDelete     TmshVerb = "delete"
	TmshGenerate   TmshVerb = "generate"
	TmshInstall    TmshVerb = "install"
	TmshLoad       TmshVerb = "load"
	TmshModify     TmshVerb = "modify"
	TmshMove       TmshVerb = "mv"
	TmshPublish    TmshVerb = "publish"
	TmshResetStats TmshVerb = "reset-stats"
	TmshRestart    TmshVerb = "restart"
	TmshRevoke     TmshVerb = "revoke"
	TmshRun        TmshVerb = "run"
	TmshSave       TmshVerb = "save"
	TmshSendMail   TmshVerb = "send-mail"
	TmshStart      TmshVerb = "start"
	TmshStop       TmshVerb = "stop"
	TmshUninstall  TmshVerb = "uninstall"
	// TmshReboot restarts the device. It has no component. An argument can select
	// a slot or a boot volume.
	TmshReboot TmshVerb = "reboot"
	// TmshShutdown stops the device. It has no component. An argument can select a
	// slot.
	TmshShutdown TmshVerb = "shutdown"
	// TmshSaveToFile writes the output of a TmshShow query to a new file in
	// /shared on the device. It has only a Query and a File.
	TmshSaveToFile TmshVerb = "save-to-file"
)

// TmshCommand is a command that can change a device.
type TmshCommand struct {
	Verb TmshVerb `json:"verb"`
	// Component is for example ltm pool.
	Component string `json:"component,omitempty"`
	// Name selects one object. The library refuses a name that can select more
	// than one. If Name and Pattern are empty, the command selects no object, and
	// a verb such as reset-stats then operates on all of them.
	Name string `json:"name,omitempty"`
	// Pattern selects each object of one folder with a name that agrees, such as
	// /Common/web*.
	Pattern string `json:"pattern,omitempty"`
	// Arguments come after the name.
	Arguments TmshArguments `json:"arguments,omitempty"`
	// Query and File are only for TmshSaveToFile. File has no folder.
	Query *TmshQuery `json:"query,omitempty"`
	File  string     `json:"file,omitempty"`
}

// TmshMode is what the device does with a transaction or a configuration.
type TmshMode string

const (
	// TmshValidate finds the errors, and changes nothing.
	TmshValidate TmshMode = "validate"
	// TmshApply makes all the changes or none.
	TmshApply TmshMode = "apply"
)

// TmshSetting is one setting of an object, as tmsh writes it. A value that is a
// list or a group has its braces.
type TmshSetting struct{ Name, Value string }

// UnmarshalJSON reads a pair.
func (setting *TmshSetting) UnmarshalJSON(data []byte) error {
	var pair [2]string
	err := json.Unmarshal(data, &pair)
	setting.Name, setting.Value = pair[0], pair[1]
	return err
}

// TmshEntry is one object in an output.
type TmshEntry struct {
	// Header is the text before the brace, such as ltm pool web.
	Header string `json:"header"`
	// Name is the name with its folder, or empty.
	Name string `json:"name"`
	// Body is the text in the braces. For an iRule, this is its source.
	Body string `json:"body"`
	// Settings are in their order. The source of an iRule has no settings.
	Settings []TmshSetting `json:"settings"`
}

// TmshOutput is the output of a query.
type TmshOutput struct {
	// Text is the text as tmsh wrote it, without the warnings.
	Text string `json:"text"`
	// Warnings say for example that a component is deprecated.
	Warnings []string `json:"warnings"`
	// Options are those that the library added and the component accepted. Without
	// raw, tmsh can round a number.
	Options []string `json:"options"`
	// Entries are the objects, or nil if the text is a table or other text.
	Entries []TmshEntry `json:"entries"`
}

// TmshDelivery is how far a change came.
type TmshDelivery string

const (
	// TmshNotSent means that the device did not get the change.
	TmshNotSent TmshDelivery = "NotSent"
	// TmshMaybeDelivered means that the result is not known. Read the objects
	// before you send another change.
	TmshMaybeDelivered TmshDelivery = "MaybeDelivered"
	// TmshAnswered means that the device refused the change.
	TmshAnswered TmshDelivery = "Answered"
)

// TmshError is returned if the device did not confirm a change. Its text has no
// value of a secret. Unwrap returns the cause.
type TmshError struct {
	Delivery TmshDelivery
	cause    error
}

// Error returns the message of the cause.
func (err *TmshError) Error() string {
	var failure *bigip.APIError
	if errors.As(err.cause, &failure) {
		return failure.Message
	}
	return err.cause.Error()
}

// Unwrap returns the cause, such as a [bigip.APIError].
func (err *TmshError) Unwrap() error { return err.cause }

// init tells the package bigip how to read the detail of a failed change.
func init() { wire.TmshFailure = tmshChangeError }

// tmshChangeError returns the TmshError for the detail of a failed change, or nil
// for a failure of another type.
func tmshChangeError(failure error, detail json.RawMessage) error {
	var fields struct {
		Tmsh *struct {
			Delivery TmshDelivery `json:"delivery"`
		} `json:"tmsh"`
	}
	if json.Unmarshal(detail, &fields) != nil || fields.Tmsh == nil {
		return nil
	}
	return &TmshError{fields.Tmsh.Delivery, failure}
}

// Read reads any component of tmsh: its configuration, its state or its manual
// page. The driver can use SSH, iControl REST or your transport, but not an
// archive.
func Read(ctx context.Context, client bigip.Client, driver transport.ReadDriver, query TmshQuery) (TmshOutput, error) {
	driver.Secrets = nil
	settings := driver
	settings.Transport = nil
	input := struct {
		Driver transport.ReadDriver `json:"driver"`
		Query  TmshQuery            `json:"query"`
	}{settings, query}
	var output TmshOutput
	err := transport.Invoke(ctx, client, driver, "tmsh_read", input, &output)
	return output, err
}

// TmshWriter changes a device through tmsh. It sends each change one time. It
// does not read the objects before or after, and it does not save the
// configuration. To save it, run TmshSave with the component sys config.
//
// If the device did not confirm a change, the error is a [TmshError]. If a secret
// is not available, it is a [secret.SecretError], and the writer sent nothing.
type TmshWriter struct {
	client bigip.Client
	// fmt cannot call ReadDriver.String through a field that is not exported,
	// and would show the password. See seal.Sealed.
	driver *seal.Sealed[transport.ReadDriver]
	// Limit is the longest time for one change. If it is zero, it is 30 seconds.
	// Over iControl REST, a request also has the limit of its connection. If the
	// context of a call ends before that, the result is not known.
	Limit time.Duration
}

// NewTmshWriter returns a writer for the device of the driver. It does not open
// a connection. The resolver of the driver gets the value of each secret.
func NewTmshWriter(client bigip.Client, driver transport.ReadDriver) TmshWriter {
	return TmshWriter{client: client, driver: seal.New(driver)}
}

// Run runs one command, and returns the text that tmsh wrote.
func (writer TmshWriter) Run(ctx context.Context, command TmshCommand) (string, error) {
	return writer.change(ctx, struct {
		Action  string      `json:"action"`
		Command TmshCommand `json:"command"`
	}{"run", command}, command)
}

// Transaction runs commands in one transaction. Each one must create, modify or
// delete one object. If the device refuses it, nothing changed.
func (writer TmshWriter) Transaction(ctx context.Context, mode TmshMode, commands ...TmshCommand) error {
	_, err := writer.change(ctx, struct {
		Action   string        `json:"action"`
		Commands []TmshCommand `json:"commands"`
		Mode     TmshMode      `json:"mode"`
	}{"transaction", append([]TmshCommand{}, commands...), mode}, commands...)
	return err
}

// Merge merges configuration text, such as the stanzas of an SCF. This is the way
// to send an iRule. Do not send a secret over iControl REST: the process list of
// the device shows the text for a short time.
func (writer TmshWriter) Merge(ctx context.Context, mode TmshMode, configuration string) error {
	_, err := writer.change(ctx, struct {
		Action        string   `json:"action"`
		Configuration string   `json:"configuration"`
		Mode          TmshMode `json:"mode"`
	}{"merge", configuration, mode})
	return err
}

// Edit changes the text of one object, as the edit command of tmsh does. The
// function gets the text without the default values, and returns the new text. If
// the text is the same, Edit sends nothing and returns false.
//
// A merge does not remove a member of a list. Another user can change the object
// between the read and the merge.
func (writer TmshWriter) Edit(ctx context.Context, mode TmshMode, component, name string, edit func(string) (string, error)) (bool, error) {
	if name == "" {
		return false, &TmshError{TmshNotSent, errors.New("an edit needs the name of an object")}
	}
	current, err := Read(ctx, writer.client, writer.driver.Get(), TmshQuery{Component: component, Name: name, WithoutDefaults: true})
	if err != nil {
		return false, &TmshError{TmshNotSent, err}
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

func (writer TmshWriter) change(ctx context.Context, change any, commands ...TmshCommand) (string, error) {
	if err := ctx.Err(); err != nil {
		return "", &TmshError{TmshNotSent, err}
	}
	driver := writer.driver.Get()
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
		if driver.Secrets == nil {
			return "", &secret.SecretError{Reason: secret.SecretNoResolver,
				Message: fmt.Sprintf("%s needs a driver with a secret resolver", token)}
		}
		lookup := secret.SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}
		value, err := secret.Resolve(ctx, driver.Secrets, lookup, token)
		if err != nil {
			return "", err
		}
		secrets = append(secrets, tmshSecret{token, value.Bytes()})
	}
	driver.Secrets = nil
	settings := driver
	settings.Transport = nil
	input := struct {
		Driver  transport.ReadDriver `json:"driver"`
		Change  any                  `json:"change"`
		Limit   float64              `json:"limit_seconds,omitempty"`
		Secrets []tmshSecret         `json:"secrets,omitempty"`
	}{settings, change, writer.Limit.Seconds(), secrets}
	var result struct {
		Output string `json:"output"`
	}
	err := transport.Invoke(ctx, writer.client, driver, "tmsh_change", input, &result)
	return result.Output, tmshFailure(err)
}

// tmshTokens adds the secrets in the arguments, each one time.
func tmshTokens(tokens []secret.SecretToken, arguments TmshArguments) []secret.SecretToken {
	for _, argument := range arguments {
		switch argument := argument.(type) {
		case secret.SecretToken:
			if !slices.Contains(tokens, argument) {
				tokens = append(tokens, argument)
			}
		case TmshArguments:
			tokens = tmshTokens(tokens, argument)
		}
	}
	return tokens
}

// tmshFailure adds the delivery to an error that has none, for example because
// the bridge process stopped.
func tmshFailure(err error) error {
	var known *TmshError
	if err == nil || errors.As(err, &known) {
		return err
	}
	var refused *bigip.APIError
	var notStarted *exec.Error
	if errors.As(err, &refused) || errors.As(err, &notStarted) {
		return &TmshError{TmshNotSent, err}
	}
	return &TmshError{TmshMaybeDelivered, err}
}
