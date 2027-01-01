// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import (
	"fmt"
	"maps"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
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
// full name. Get one from [Device.Key], which checks the kind. [Key.Part]
// gives the key of a part. Compare keys with ==: two keys of parts are equal
// only if the same object has them.
type Key struct {
	Kind string
	Name string

	// owner is the Key of the object that has a part, or nil.
	owner any
}

// Part returns the key of a part of the object, such as a member of a pool:
// ltm/pool/members and /Common/web1:80. [Transaction.Add] and
// [Transaction.Delete] take it.
func (key Key) Part(kind, name string) Key { return Key{Kind: kind, Name: name, owner: key} }

// Parent returns the key of the object that has a part. It is false for a key
// of no part.
func (key Key) Parent() (Key, bool) {
	owner, ok := key.owner.(Key)
	return owner, ok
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

// ClassificationKind says whether the observed marker establishes a system or user object.
type ClassificationKind uint32

const (
	ClassificationUnknown ClassificationKind = iota
	ClassificationSystem
	ClassificationUser
)

// Classification carries the observed marker and its source.
// Field and Source are empty for ClassificationUnknown.
type Classification struct {
	Kind        ClassificationKind
	Field       string
	Source      string
	Revision    uint64
	HasRevision bool
}

// Observation is the facts about one object from one source. It never changes.
type Observation struct {
	lent           unsafe.Pointer // the observation of the library, while its view is open
	key            Key
	source         string
	presence       Presence
	revision       uint64
	hasRevision    bool
	classification Classification
	fields         []Field
	parts          []Part
	blocks         map[string][]*Observation
	sources        map[string]string
	differences    map[string][]SourceField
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

// Classification returns the observed classification and marker provenance without I/O.
func (observation *Observation) Classification() Classification { return observation.classification }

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
// empty for a device with one driver.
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
// first driver in the order of the [Drivers].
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
	for _, blocks := range observation.blocks {
		for _, block := range blocks {
			block.attach(differences)
		}
	}
}

// Blocks returns the nested blocks of a field in the order of the source, such
// as explicit-proxy of an HTTP profile. A field with one block gives at most one.
func (observation *Observation) Blocks(field string) []*Observation {
	return slices.Clone(observation.blocks[field])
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
	refused      map[string]error
	index        sync.Once
	byKey        map[Key]*Observation
	readAt       time.Time
}

// ReadAt returns the time of the oldest answer in the view. It is false if the
// source does not tell it.
func (view *View) ReadAt() (time.Time, bool) { return view.readAt, !view.readAt.IsZero() }

// retainedView is the view of the library that a load keeps, for an adoption
// that names the view and for the links between the objects.
type retainedView interface {
	release()
	links(object unsafe.Pointer, field, through, kind string) (lentLinks, error)
	users(object unsafe.Pointer) (lentLinks, bool, error)
	fieldError(object unsafe.Pointer, field string) error
	kindError(kind string) error
	partsError(object unsafe.Pointer, field, kind string) error
	objectError(key Key) error
	pair(certificate unsafe.Pointer, other retainedView, key unsafe.Pointer) (bool, error)
	variable(key unsafe.Pointer, part variablePart) (VariableValue, VariableRange, error)
	documentObject(pointer string, index int) (Key, error)
	named(kinds []string, name string) (Key, error)
	certificateExpiryInventory() (CertificateExpiryInventory, error)
	certificateFindings() (CertificateFindings, error)
	sslProfileFindings() ([]SSLProfile, error)
}

// lentLinks are links with the key of each target in place of the object.
type lentLinks struct {
	links []Link
	keys  []Key
}

// Reason tells why a link leads to no object.
type Reason string

// The reasons.
const (
	// NotConfigured is a field that is not set.
	NotConfigured Reason = "not-configured"
	// NotFound is a name that no object of the device has.
	NotFound Reason = "not-found"
	// NotLoaded is an object that the load did not read.
	NotLoaded Reason = "not-loaded"
)

// Link is one link between two objects of a view.
type Link struct {
	// Name is the full path of the target, also of one that the view does not
	// have. It is empty for a link that is not set.
	Name string
	// Field is the catalogue name of the field that has the link.
	Field string
	// Object is the other object, or nil.
	Object *Observation
	// Reason tells why there is no object, or is empty.
	Reason Reason
	// Err is the error of a link that leads to no object, or nil.
	Err error
}

// find returns the object or the part of a key.
func (view *View) find(key Key) *Observation {
	view.index.Do(func() {
		view.byKey = make(map[Key]*Observation, len(view.observations))
		var add func(*Observation)
		add = func(found *Observation) {
			view.byKey[found.key] = found
			for _, part := range found.parts {
				add(part.Observation)
			}
			for _, blocks := range found.blocks {
				for _, block := range blocks {
					add(block)
				}
			}
		}
		for _, found := range view.observations {
			add(found)
		}
	})
	return view.byKey[key]
}

// owned returns the view of the library for a call with objects of this view.
func (view *View) owned(objects ...*Observation) (retainedView, error) {
	for _, object := range objects {
		if object == nil || view.find(object.key) != object {
			return nil, &bigip.Error{Code: "bigip.go.view", Class: bigip.ClassInvalid, Message: "the object is not from this view"}
		}
	}
	return view.library()
}

func (view *View) library() (retainedView, error) {
	if view.native == nil {
		return nil, &bigip.Error{Code: "bigip.go.closed", Class: bigip.ClassInvalid, Message: "the view is not from a load"}
	}
	return view.native, nil
}

// connect gives each link its object.
func (view *View) connect(lent lentLinks) []Link {
	for index, key := range lent.keys {
		if key.Kind != "" {
			lent.links[index].Object = view.find(key)
		}
	}
	return lent.links
}

// Links returns the links of a field of an object of this view, in the order of
// the device. It does no I/O. For links that are parts with settings, through is
// the field of each part that has the link. With a kind, it returns only the
// links that lead to an object of the kind, or that fail and could be of the
// kind. A program normally uses the typed objects of the package objects.
func (view *View) Links(object *Observation, field, through, kind string) ([]Link, error) {
	library, err := view.owned(object)
	if err != nil {
		return nil, err
	}
	lent, err := library.links(object.lent, field, through, kind)
	return view.connect(lent), err
}

// Users returns each object of the view that has a link to an object. complete
// is false if an object that the load did not read can be a user too.
func (view *View) Users(object *Observation) (users []Link, complete bool, err error) {
	library, err := view.owned(object)
	if err != nil {
		return nil, false, err
	}
	lent, complete, err := library.users(object.lent)
	return view.connect(lent), complete, err
}

// FieldError tells why a field has no value to read, or returns nil for a field
// that has a value or is not set.
func (view *View) FieldError(object *Observation, field string) error {
	library, err := view.owned(object)
	if err != nil {
		return err
	}
	return library.fieldError(object.lent, field)
}

// PartsError tells why the parts of an object are not a complete list: the
// source did not give every part of the field. It is nil for a list that is
// right, also if it is empty.
func (view *View) PartsError(object *Observation, field, kind string) error {
	library, err := view.owned(object)
	if err != nil {
		return err
	}
	return library.partsError(object.lent, field, kind)
}

// KindError tells why the list of the objects of a kind is not complete: the
// device refused the kind, or the load did not read it. It is nil for a list
// that is right, also if it is empty.
func (view *View) KindError(kind string) error {
	library, err := view.library()
	if err != nil {
		return err
	}
	return library.kindError(kind)
}

// ObjectError tells why the view cannot say if an object exists: the device
// refused the kind, or the load did not read the object. It is nil for an object
// that the device does not have.
func (view *View) ObjectError(key Key) error {
	library, err := view.library()
	if err != nil {
		return err
	}
	return library.objectError(key)
}

// IsPair tells if a certificate file of this view and a key file of a view have
// the same public key. It returns an error if a source does not give one of the
// two public keys, for example for a key with a passphrase.
func (view *View) IsPair(certificate *Observation, keys *View, key *Observation) (bool, error) {
	library, err := view.owned(certificate)
	if err != nil {
		return false, err
	}
	other, err := keys.owned(key)
	if err != nil {
		return false, err
	}
	return library.pair(certificate.lent, other, key.lent)
}

// Refused returns the error of each kind that the device refused in a load with
// [LoadOptions.Partial].
func (view *View) Refused() map[string]error { return maps.Clone(view.refused) }

// Close frees the view of the library, which [Device.Adopt] and the links use.
// The observations stay readable. A finaliser also frees it.
func (view *View) Close() error {
	if view.native != nil {
		view.native.release()
	}
	return nil
}

// SourceDifference is one field that two drivers of a device give with
// different values. The view keeps the value of the first driver in the order
// of the [Drivers].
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

// Get returns the object or the part of a key. It is false if the view does not have it.
func (view *View) Get(key Key) (*Observation, bool) {
	found := view.find(key)
	return found, found != nil
}

// LoadOptions selects what [Device.Load] reads. Give kinds, or keys, or both.
type LoadOptions struct {
	// Kinds reads every object of each catalogue kind, such as ltm/pool.
	Kinds []string
	// Keys reads objects by key.
	Keys []Key
	// Follow names the link paths to follow, such as pool.
	Follow []string
	// Whole says that the account sees every partition, so a missing object is
	// absent and not unknown.
	Whole bool
	// Partial keeps the load if the device refuses a kind. [View.Refused] gives
	// the error of each such kind.
	Partial bool
	// MaxAge is the age of the oldest answer of a [CachedDriver] to use, or nil
	// for the limit of the cache. With new(time.Duration(0)) the device answers,
	// and the caches keep the new answer.
	MaxAge *time.Duration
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
// inverse, the owners that change in place and the warnings of a transaction.
// It never changes.
type Preview struct {
	digest       string
	ready        bool
	json         []byte
	changes      []Change
	blockers     []error
	irreversible []error
	inPlace      []error
	warnings     []error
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

// Warnings returns what the plan cannot check and the program should, each with
// the object as the target and the advice as the message. A warning blocks
// nothing.
func (preview *Preview) Warnings() []error { return slices.Clone(preview.warnings) }

// Groups returns the ordered groups of a plan for a device with more than one
// driver. It is empty when one driver carries the whole change as one switch. A commit
// refuses groups until [Transaction.AcceptOrdered].
func (preview *Preview) Groups() []Group {
	copied := slices.Clone(preview.groups)
	for index := range copied {
		copied[index].Keys = slices.Clone(copied[index].Keys)
	}
	return copied
}

// RunStatus is a snapshot of the run's journal record. The value remains
// usable after [Run.Close]. Call [Run.Status] again for the current record.
// See [Read a run status] for the lost-reply workflow.
//
// [Read a run status]: https://bitwisecook.github.io/bigip-control-rs/bindings/go/docs/errors-and-recovery.html#read-a-run-status
type RunStatus struct {
	// ID identifies the admitted run. Save it with the authority and journal
	// identity for [Adaptor.Run].
	ID string
	// State is the recorded phase. In-doubt requires recovery evidence.
	// Committed records a commit by this run. Satisfied records that the
	// desired values were already present.
	State string
	// Attempts counts attempt records in the journal. Use transport evidence
	// to count requests sent to a device.
	Attempts uint32
	// Cause is the recorded failure, uncertainty or missing item found during
	// an inverse. It is nil when the record has no cause. Inspect it with State.
	Cause error
}

// WaitError says that the context of a call ended its wait. It unwraps to the
// error of the context, such as context.DeadlineExceeded. The run continues.
type WaitError struct {
	// Run is the ID of the run if it was admitted when the wait ended, or empty.
	// [Transaction.Run] gives the run later, and [Adaptor.Run] finds it by ID.
	Run string
	// Delivery is how far a raw request had come when the wait ended: not-sent or
	// maybe-delivered. After maybe-delivered, read the objects before you send
	// another change.
	Delivery string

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
