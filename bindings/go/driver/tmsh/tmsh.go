// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package tmsh has the requests and the replies of tmsh. A native.TmshDriver, in
// the package adaptor/native, reads a [TmshQuery], and its writer runs a
// [TmshCommand].
package tmsh

import (
	"cmp"
	"encoding/json"
	"errors"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

// TmshArgument is a part of a tmsh request after the component and the name. It
// is a [TmshWord], a [TmshArguments] or a secret.SecretToken. A token is the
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
	TmshNotSent TmshDelivery = "not-sent"
	// TmshMaybeDelivered means that the result is not known. Read the objects
	// before you send another change.
	TmshMaybeDelivered TmshDelivery = "maybe-delivered"
	// TmshAnswered means that the device refused the change.
	TmshAnswered TmshDelivery = "answered"
)

// TmshError is returned if the device did not confirm a change. Its text has no
// value of a secret. Unwrap returns the cause.
type TmshError struct {
	Delivery TmshDelivery
	// Err is the cause.
	Err error
}

// Error returns the message of the cause.
func (err *TmshError) Error() string {
	var failure *bigip.APIError
	if errors.As(err.Err, &failure) {
		return failure.Message
	}
	return err.Err.Error()
}

// Unwrap returns the cause, such as a [bigip.APIError].
func (err *TmshError) Unwrap() error { return err.Err }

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
