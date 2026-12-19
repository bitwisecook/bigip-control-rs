// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import (
	"context"
	"fmt"
	"maps"
	"net/http"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unsafe"
)

// ValueKind is the type of a [Value].
type ValueKind uint8

// The types of a value. The zero [Value] is a null.
const (
	NullValue ValueKind = iota
	TextValue
	IntegerValue
	FlagValue
	AddressValue
	EndpointValue
	ListValue
	// PendingValue is a value that another resource gives later. Only
	// [Transaction.Add] and [Transaction.Converge] accept it.
	PendingValue
)

var valueKinds = [...]string{"null", "text", "integer", "flag", "address", "endpoint", "list", "pending"}

// String returns the name of the type.
func (kind ValueKind) String() string {
	if int(kind) < len(valueKinds) {
		return valueKinds[kind]
	}
	return "ValueKind(" + strconv.Itoa(int(kind)) + ")"
}

// Value is a tagged value of a field. It never changes. The zero value is a
// null.
type Value struct {
	kind    ValueKind
	flag    bool
	integer int64
	text    string
	items   []Value
}

// Text returns a value of text.
func Text(text string) Value { return Value{kind: TextValue, text: text} }

// Integer returns an integer value.
func Integer(integer int64) Value { return Value{kind: IntegerValue, integer: integer} }

// Flag returns a value of true or false.
func Flag(flag bool) Value { return Value{kind: FlagValue, flag: flag} }

// Address returns an address in its text form, such as 10.0.0.1%2.
func Address(text string) Value { return Value{kind: AddressValue, text: text} }

// Endpoint returns an endpoint in its text form, such as 10.0.0.1%2:443.
func Endpoint(text string) Value { return Value{kind: EndpointValue, text: text} }

// List returns a list of values. A list has no null.
func List(items ...Value) Value {
	return Value{kind: ListValue, items: slices.Clone(items)}
}

// Pending returns a value that the source gives later. Qualify refuses the
// transaction until a later edit gives the value.
func Pending(source string) Value { return Value{kind: PendingValue, text: source} }

// Kind returns the type of the value.
func (value Value) Kind() ValueKind { return value.kind }

// IsNull is true for a null.
func (value Value) IsNull() bool { return value.kind == NullValue }

// Text returns the text of a text, an address, an endpoint or a list, and the
// source of a pending value.
func (value Value) Text() (string, bool) {
	switch value.kind {
	case TextValue, AddressValue, EndpointValue, PendingValue:
		return value.text, true
	case ListValue:
		return value.String(), true
	}
	return "", false
}

// Integer returns the integer of an integer value.
func (value Value) Integer() (int64, bool) { return value.integer, value.kind == IntegerValue }

// Flag returns the flag of a flag value.
func (value Value) Flag() (bool, bool) { return value.flag, value.kind == FlagValue }

// Items returns a copy of the items of a list, or nil.
func (value Value) Items() []Value { return slices.Clone(value.items) }

// String returns the value as text for people.
func (value Value) String() string {
	switch value.kind {
	case NullValue:
		return "null"
	case IntegerValue:
		return strconv.FormatInt(value.integer, 10)
	case FlagValue:
		return strconv.FormatBool(value.flag)
	case ListValue:
		if value.text != "" {
			return value.text
		}
		texts := make([]string, len(value.items))
		for index, item := range value.items {
			texts[index] = item.String()
		}
		return "[" + strings.Join(texts, " ") + "]"
	case PendingValue:
		return "pending(" + value.text + ")"
	}
	return value.text
}

// Equal is true if the two values have the same type and content.
func (value Value) Equal(other Value) bool {
	if value.kind != other.kind || value.flag != other.flag || value.integer != other.integer {
		return false
	}
	if value.kind == ListValue {
		return slices.EqualFunc(value.items, other.items, Value.Equal)
	}
	return value.text == other.text
}

// Key is the key of an object: its catalogue kind, such as ltm/pool, and its
// full name. Get one from [Device.Key], which checks the kind.
type Key struct {
	Kind string
	Name string
}

// String returns the kind and the name.
func (key Key) String() string { return key.Kind + " " + key.Name }

// Presence says whether an object exists.
type Presence int8

const (
	// PresenceUnknown says that no source can tell.
	PresenceUnknown Presence = iota
	// Present says that the object exists.
	Present
	// Absent says that a read proved that the object does not exist.
	Absent
)

// String returns present, absent or unknown.
func (presence Presence) String() string {
	switch presence {
	case Present:
		return "present"
	case Absent:
		return "absent"
	}
	return "unknown"
}

// FieldState is the state of a field.
type FieldState uint8

const (
	// Known says that the field has a value.
	Known FieldState = iota
	// Null says that the source gave an explicit null.
	Null
	// Unset says that the source proved that the field is not set.
	Unset
	// Unread says that the source did not give the field.
	Unread
	// Opaque is a value that the catalogue does not describe. Its text is as
	// the source wrote it.
	Opaque
)

var fieldStates = [...]string{"known", "null", "unset", "unread", "opaque"}

// String returns the name of the state.
func (state FieldState) String() string {
	if int(state) < len(fieldStates) {
		return fieldStates[state]
	}
	return "FieldState(" + strconv.Itoa(int(state)) + ")"
}

// Field is one field of an observation. Value is the value of a Known field,
// and the text of an Opaque one.
type Field struct {
	Name  string
	State FieldState
	Value Value
}

// Observation is the facts about one object from one source. It never changes.
type Observation struct {
	key         Key
	source      string
	presence    Presence
	revision    uint64
	hasRevision bool
	fields      []Field
	parts       []Part
	sources     map[string]string
	differences map[string][]SourceField
}

// SourceField is a field as one driver of the device gives it.
type SourceField struct {
	// Source is the driver, such as rest or tmsh.
	Source string
	Field  Field
}

// Part is a named part of an object, such as a member of a pool.
type Part struct {
	Name        string
	Observation *Observation
}

// Key returns the key of the object.
func (observation *Observation) Key() Key { return observation.key }

// Source returns the source of the facts, such as rest or archive.
func (observation *Observation) Source() string { return observation.source }

// Presence says whether the object exists.
func (observation *Observation) Presence() Presence { return observation.presence }

// Revision returns the revision of the object, if the source gives one.
func (observation *Observation) Revision() (uint64, bool) {
	return observation.revision, observation.hasRevision
}

// Fields returns the fields in name order.
func (observation *Observation) Fields() []Field { return slices.Clone(observation.fields) }

// Field returns a field by its catalogue name. It is false if the source did
// not give the field.
func (observation *Observation) Field(name string) (Field, bool) {
	for _, field := range observation.fields {
		if field.Name == name {
			return field, true
		}
	}
	return Field{}, false
}

// Sources returns the driver of each field that another driver of the device
// gave, because the driver of [Observation.Source] does not give it. It is
// empty for a profile with one driver.
func (observation *Observation) Sources() map[string]string {
	return maps.Clone(observation.sources)
}

// SourceOf returns the driver that gave a field.
func (observation *Observation) SourceOf(name string) string {
	if driver, ok := observation.sources[name]; ok {
		return driver
	}
	return observation.source
}

// Differences returns each field that another driver gives with a different
// value: each other driver and its field. The field keeps the value of the
// first driver in the order of the profile.
func (observation *Observation) Differences() map[string][]SourceField {
	copied := make(map[string][]SourceField, len(observation.differences))
	for name, others := range observation.differences {
		copied[name] = slices.Clone(others)
	}
	return copied
}

// attach gives the observation and its parts their differences.
func (observation *Observation) attach(differences []SourceDifference) {
	for _, difference := range differences {
		if difference.Key != observation.key {
			continue
		}
		if observation.differences == nil {
			observation.differences = map[string][]SourceField{}
		}
		observation.differences[difference.Field] = append(observation.differences[difference.Field], difference.Others...)
	}
	for _, part := range observation.parts {
		part.Observation.attach(differences)
	}
}

// Parts returns the parts in name order.
func (observation *Observation) Parts() []Part { return slices.Clone(observation.parts) }

// Part returns a part by its name.
func (observation *Observation) Part(name string) (*Observation, bool) {
	for _, part := range observation.parts {
		if part.Name == name {
			return part.Observation, true
		}
	}
	return nil, false
}

// View is a loaded view. It never changes, and access does no I/O.
type View struct {
	authority    string
	observations []*Observation
	differences  []SourceDifference
	native       retainedView
}

// retainedView is the view of the library that a load keeps, for an adoption
// that names the view.
type retainedView interface{ release() }

// Close frees the view of the library that the view keeps for
// [Device.Adopt]. The view stays readable. A finaliser also frees it.
func (view *View) Close() error {
	if view.native != nil {
		view.native.release()
	}
	return nil
}

// SourceDifference is one field that two drivers of a device give with
// different values. The view keeps the value of the first driver in the order
// of the profile.
type SourceDifference struct {
	// Key is the object or the part.
	Key Key
	// Field is the catalogue name of the field.
	Field string
	// Kept is the field that the view keeps, or nil.
	Kept *Field
	// Source is the driver of the kept field.
	Source string
	// Others is each other driver and its field.
	Others []SourceField
}

// Differences returns each field that two drivers of the device give with
// different values, in key order, the parts after their object.
func (view *View) Differences() []SourceDifference {
	copied := slices.Clone(view.differences)
	for index := range copied {
		copied[index].Others = slices.Clone(copied[index].Others)
	}
	return copied
}

// Authority returns the authority of the device.
func (view *View) Authority() string { return view.authority }

// Len returns the number of objects.
func (view *View) Len() int { return len(view.observations) }

// Observations returns the objects in key order.
func (view *View) Observations() []*Observation { return slices.Clone(view.observations) }

// Keys returns the keys in key order.
func (view *View) Keys() []Key {
	keys := make([]Key, len(view.observations))
	for index, observation := range view.observations {
		keys[index] = observation.key
	}
	return keys
}

// Get returns the object of a key. It is false if the view does not have it.
func (view *View) Get(key Key) (*Observation, bool) {
	for _, observation := range view.observations {
		if observation.key == key {
			return observation, true
		}
	}
	return nil, false
}

// LoadOptions selects what [Device.Load] reads. Give a kind, or keys, or both.
type LoadOptions struct {
	// Kind reads every object of a catalogue kind, such as ltm/pool.
	Kind string
	// Keys reads objects by key.
	Keys []Key
	// Follow names the link paths to follow, such as pool.
	Follow []string
	// Whole says that the account sees every partition, so a missing object is
	// absent and not unknown.
	Whole bool
}

// Adoption is what [Device.Adopt] records.
type Adoption struct {
	// Owner is the owner, such as an application.
	Owner string
	// Managed names the managed fields. None is the full object.
	Managed []string
	// Actor is who adopts.
	Actor string
	// Approval is the approval, such as a change ticket.
	Approval string
	// Expected is the view of the review, or nil. With it, each object must be
	// as that view read it.
	Expected *View
}

// Claim is an ownership claim of one object, in the journal of the adaptor.
type Claim struct {
	// Authority is the authority of the device.
	Authority string
	// Key is the object.
	Key Key
	// Owner is the owner, such as an application.
	Owner string
	// Managed names the managed fields. None is the full object.
	Managed []string
	// Revision is the revision at the adoption, or nil when the source gave
	// none.
	Revision *uint64
	// Digest is the digest of the object at the adoption.
	Digest string
	// Actor is who adopted.
	Actor string
	// Approval is the approval, such as a change ticket.
	Approval string
	// At is the time of the adoption, in whole seconds.
	At time.Time
}

// Change is one change of a preview.
type Change struct {
	// Key is the object.
	Key Key
	// Path is the path of the field.
	Path []string
	// Classification is such as managed_change, pending or no_change.
	Classification string
	// Before is the value before the change, or a null.
	Before Value
	// Operation is the edit: set, clear, pending, secret and others.
	Operation string
	// Value is the value of the edit, or a null. A secret has no value here.
	Value Value
}

// Preview is the changes, the units, the blockers, the steps without an
// inverse and the owners that change in place of a transaction. It never
// changes.
type Preview struct {
	digest       string
	ready        bool
	json         []byte
	changes      []Change
	blockers     []error
	irreversible []error
	inPlace      []error
	groups       []Group
}

// Group is one ordered group of a plan: the driver, and the objects that it
// changes in its own native transaction.
type Group struct {
	// Driver is the driver of the group, such as tmsh.
	Driver string
	// Keys are the objects of the group.
	Keys []Key
}

// Digest returns the digest that a stored preview and an approval name.
func (preview *Preview) Digest() string { return preview.digest }

// Ready is true when nothing blocks the change.
func (preview *Preview) Ready() bool { return preview.ready }

// JSON returns the whole preview as JSON: changes, units, requirements and
// blockers. It has no secret.
func (preview *Preview) JSON() []byte { return slices.Clone(preview.json) }

// Changes returns the changes.
func (preview *Preview) Changes() []Change { return slices.Clone(preview.changes) }

// Blockers returns the errors that block the change.
func (preview *Preview) Blockers() []error { return slices.Clone(preview.blockers) }

// Irreversible returns the steps that have no inverse, each with the code
// bigip.preview.irreversible, the target and the reason. A commit refuses them
// until [Transaction.AcceptIrreversible].
func (preview *Preview) Irreversible() []error { return slices.Clone(preview.irreversible) }

// InPlace returns each owner that traffic uses and that changes in place,
// before the switch, after [Transaction.Activation] with "in-place": each has
// the code bigip.activation.in-place, the owner as the target and the effect
// as the message.
func (preview *Preview) InPlace() []error { return slices.Clone(preview.inPlace) }

// Groups returns the ordered groups of a plan for an [Ordered] profile. It is
// empty when one driver carries the whole change as one switch. A commit
// refuses groups until [Transaction.AcceptOrdered].
func (preview *Preview) Groups() []Group {
	copied := slices.Clone(preview.groups)
	for index := range copied {
		copied[index].Keys = slices.Clone(copied[index].Keys)
	}
	return copied
}

// RunStatus is the status of a run, from the journal.
type RunStatus struct {
	// ID is the run ID.
	ID string
	// State is such as admitted, committed, satisfied or in-doubt.
	State string
	// Attempts is the number of attempts.
	Attempts uint32
}

// Driver sends the iControl REST requests of the library with your HTTP
// client. It is an interface that you own: [DriverFunc] makes one from a
// function.
//
// Send sends the request one time and gives the answer of the device, with any
// status. Add the credentials and a time limit, and do not follow a redirect.
// An error says that there is no answer, so the result is not known. The
// library calls Send in a goroutine of its own for each request, and can call
// it from more than one goroutine at a time.
type Driver interface {
	Send(ctx context.Context, request *Request) (*Response, error)
}

// DriverFunc is a function that is a [Driver].
type DriverFunc func(ctx context.Context, request *Request) (*Response, error)

// Send calls the function.
func (send DriverFunc) Send(ctx context.Context, request *Request) (*Response, error) {
	return send(ctx, request)
}

// Request is one iControl REST request of the library. The body can contain the
// value of a secret: do not log it. The library overwrites the body after Send
// returns, so do not keep it.
type Request struct {
	// Method is the HTTP method, such as GET.
	Method string
	// Target is the path and the query, without the host.
	Target string
	// Header has no credentials.
	Header http.Header
	// Body is empty for a read.
	Body []byte

	exchange *exchange
}

// Response is the answer of the device.
type Response struct {
	// Status is the HTTP status, from 100 to 999.
	Status int
	Header http.Header
	Body   []byte

	answered bool
}

// exchange is the request and the answer of the library during one call of a
// driver. They are valid only while live is true.
type exchange struct {
	lock    sync.Mutex
	live    bool
	message unsafe.Pointer
	answer  unsafe.Pointer
}

// WaitError says that the context of a call ended its wait. It unwraps to the
// error of the context, such as context.DeadlineExceeded. The run continues.
type WaitError struct {
	// Run is the ID of the run if it was admitted when the wait ended, or empty.
	// [Transaction.Run] gives the run later, and [Adaptor.Run] finds it by ID.
	Run string

	err error
}

// Error says that the wait ended.
func (err *WaitError) Error() string {
	if err.Run != "" {
		return fmt.Sprintf("the wait ended: %v; run %s continues", err.err, err.Run)
	}
	return fmt.Sprintf("the wait ended: %v", err.err)
}

// Unwrap returns the error of the context.
func (err *WaitError) Unwrap() error { return err.err }
