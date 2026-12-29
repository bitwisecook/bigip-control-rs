// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import (
	"bytes"
	"encoding/json"
	"fmt"
)

// OnboardingExtension is the Declarative Onboarding extension of a device, and
// the range of schema versions that it takes.
type OnboardingExtension struct {
	Version       string `json:"version"`
	SchemaCurrent string `json:"schema_current"`
	SchemaMinimum string `json:"schema_minimum"`
}

// OnboardingTaskState is the state that Declarative Onboarding reports for a
// task. A later version can give another word.
type OnboardingTaskState string

// The states that this version knows.
const (
	OnboardingRunning   OnboardingTaskState = "running"
	OnboardingSucceeded OnboardingTaskState = "succeeded"
	OnboardingFailed    OnboardingTaskState = "failed"
	// OnboardingUnknown says that the reply gives no evidence of a result.
	OnboardingUnknown OnboardingTaskState = "unknown"
)

// OnboardingTask is what a device reports about one task.
type OnboardingTask struct {
	ID    string              `json:"id"`
	State OnboardingTaskState `json:"state"`
	// ResultCode is the code in the result. It can differ from the HTTP status,
	// and is nil if the reply has none.
	ResultCode *uint16 `json:"result_code"`
	// RolledBack is true if the reply reports a rollback, which can be
	// incomplete.
	RolledBack bool `json:"rolled_back"`
	// MessageID is the identifier of the BIG-IP message, or empty.
	MessageID string `json:"message_id"`
}

// OnboardingEntry is an entry of a document, with the names of its properties.
type OnboardingEntry struct {
	Class string `json:"class"`
	// Name is empty for the tenant itself.
	Name       string   `json:"name"`
	Properties []string `json:"properties"`
}

// OnboardingHistory is the last document that a device deployed.
type OnboardingHistory struct {
	// State is applied, empty for a device without a deployment, or unknown.
	State   string            `json:"state"`
	Entries []OnboardingEntry `json:"entries"`
}

// OnboardingInspection is what Declarative Onboarding reads from the device.
type OnboardingInspection struct {
	// State is inspected, or refused with a code and the reasons.
	State   string            `json:"state"`
	Entries []OnboardingEntry `json:"entries"`
	Code    uint16            `json:"code"`
	Reasons []string          `json:"reasons"`
}

// OnboardingSideEffectKind is the type of a side effect. A later version can
// give another word.
type OnboardingSideEffectKind string

// The side effects that this version knows, and the fields that each one has.
const (
	// OnboardingRemove, OnboardingMayRemove and OnboardingCreate have Class and
	// Name.
	OnboardingRemove    OnboardingSideEffectKind = "remove"
	OnboardingMayRemove OnboardingSideEffectKind = "may-remove"
	OnboardingCreate    OnboardingSideEffectKind = "create"
	// OnboardingRemoveCommunities and OnboardingCreateCommunities have Count.
	OnboardingRemoveCommunities OnboardingSideEffectKind = "remove-communities"
	OnboardingCreateCommunities OnboardingSideEffectKind = "create-communities"
	// OnboardingOtherCommunities has Device and Document.
	OnboardingOtherCommunities OnboardingSideEffectKind = "other-communities"
	// OnboardingModule has Module, From and To.
	OnboardingModule OnboardingSideEffectKind = "module"
)

// OnboardingSideEffect is a change that a deployment can make outside the
// document. Its kind says which fields it has.
type OnboardingSideEffect struct {
	Kind OnboardingSideEffectKind `json:"kind"`
	// Text is the effect as a sentence.
	Text  string `json:"text"`
	Class string `json:"class"`
	Name  string `json:"name"`
	// Count is a number of SNMP communities. Device and Document are the numbers
	// on the device and in the document.
	Count    int `json:"count"`
	Device   int `json:"device"`
	Document int `json:"document"`
	// Module changes its provisioning level From one level To another.
	Module string `json:"module"`
	From   string `json:"from"`
	To     string `json:"to"`
}

// String returns the effect as a sentence.
func (effect OnboardingSideEffect) String() string { return effect.Text }

// OnboardingPreview is the scope of a deployment. It has names and no values.
type OnboardingPreview struct {
	// Requested are the entries of the document.
	Requested []OnboardingEntry    `json:"requested"`
	Previous  OnboardingHistory    `json:"previous"`
	Observed  OnboardingInspection `json:"observed"`
	// KnownClasses are the classes of the document and of the last one.
	KnownClasses []string `json:"known_classes"`
	// PossibleRestores are the entries that only the last document has. It is nil
	// if they are not known, and empty if there are none.
	PossibleRestores []OnboardingEntry      `json:"possible_restores"`
	SideEffects      []OnboardingSideEffect `json:"side_effects"`
	// SideEffectsKnown is false if SideEffects has only the classes that the
	// document names.
	SideEffectsKnown bool `json:"side_effects_known"`
	// UnknownVariables are database variables that the device does not have. A
	// deployment refuses them.
	UnknownVariables []string `json:"unknown_variables"`
	// WrongVariables gives the reason for each database variable with a value
	// that the device does not permit. A deployment refuses them.
	WrongVariables map[string]string `json:"wrong_variables"`
}

// OnboardingEffect is what a document does to a field. A later version can give
// another word.
type OnboardingEffect string

// The effects that this version knows.
const (
	// OnboardingSame says that the device has the value already.
	OnboardingSame   OnboardingEffect = "same"
	OnboardingChange OnboardingEffect = "change"
	// OnboardingNew says that the device does not have the object or the entry.
	OnboardingNew OnboardingEffect = "create"
	// OnboardingExtra says that only the device has this entry.
	OnboardingExtra OnboardingEffect = "extra"
	// OnboardingSecret says that the value is a secret, so nothing compares it.
	OnboardingSecret OnboardingEffect = "secret"
	// OnboardingUnclear has a reason.
	OnboardingUnclear OnboardingEffect = "unclear"
)

// OnboardingFieldChange is a native field that a document sets.
type OnboardingFieldChange struct {
	// Paths are the JSON pointers of the properties that set the field. It is
	// empty for an entry that only the device has.
	Paths []string
	// Key is the object, or nil if the document does not name it.
	Key    *Key
	Field  string
	Effect OnboardingEffect
	// Reason is why the effect is unclear: no_name, packed, not_read, no_type,
	// form or empty.
	Reason string
	// Now is the field on the device, and After the field in the document. Each is
	// nil if there is none, and for a secret.
	Now, After *Field
}

// OnboardingUnmapped is a property that the library knows no native field for.
type OnboardingUnmapped struct {
	Class string `json:"class"`
	// Path is the JSON pointer of the property.
	Path string `json:"path"`
}

// OnboardingChanges is what a document does to the native fields of a device.
type OnboardingChanges struct {
	Fields   []OnboardingFieldChange `json:"fields"`
	Unmapped []OnboardingUnmapped    `json:"unmapped"`
}

type reportKey struct {
	Kind   string     `json:"kind"`
	Name   string     `json:"name"`
	Parent *reportKey `json:"parent"`
}

func (key *reportKey) key() Key {
	if key.Parent == nil {
		return Key{Kind: key.Kind, Name: key.Name}
	}
	return key.Parent.key().Part(key.Kind, key.Name)
}

type reportField struct {
	State string          `json:"state"`
	Value json.RawMessage `json:"value"`
}

func (field *reportField) field(name string) (*Field, error) {
	if field == nil {
		return nil, nil
	}
	found := &Field{Name: name}
	switch field.State {
	case "known":
		var value any
		reader := json.NewDecoder(bytes.NewReader(field.Value))
		reader.UseNumber()
		if err := reader.Decode(&value); err != nil {
			return nil, err
		}
		var err error
		found.Value, err = reportValue(value)
		return found, err
	case "null":
		found.State = Null
	case "unset":
		found.State = Unset
	case "opaque":
		found.State = Opaque
		var text string
		if json.Unmarshal(field.Value, &text) != nil {
			text = string(field.Value)
		}
		found.Value = Text(text)
	default:
		found.State = Unread
	}
	return found, nil
}

func reportValue(value any) (Value, error) {
	switch value := value.(type) {
	case bool:
		return Flag(value), nil
	case string:
		return Text(value), nil
	case json.Number:
		integer, err := value.Int64()
		return Integer(integer), err
	case []any:
		items := make([]Value, len(value))
		for index, item := range value {
			var err error
			if items[index], err = reportValue(item); err != nil {
				return Value{}, err
			}
		}
		return List(items...), nil
	}
	return Value{}, fmt.Errorf("a report has a value of the type %T", value)
}

// UnmarshalJSON reads one field of the report of the library.
func (change *OnboardingFieldChange) UnmarshalJSON(text []byte) error {
	var report struct {
		Paths  []string         `json:"paths"`
		Key    *reportKey       `json:"key"`
		Field  string           `json:"field"`
		Effect OnboardingEffect `json:"effect"`
		Reason string           `json:"reason"`
		Now    *reportField     `json:"now"`
		After  *reportField     `json:"after"`
	}
	err := json.Unmarshal(text, &report)
	if err != nil {
		return err
	}
	*change = OnboardingFieldChange{Paths: report.Paths, Field: report.Field, Effect: report.Effect, Reason: report.Reason}
	if report.Key != nil {
		key := report.Key.key()
		change.Key = &key
	}
	if change.Now, err = report.Now.field(report.Field); err != nil {
		return err
	}
	change.After, err = report.After.field(report.Field)
	return err
}
