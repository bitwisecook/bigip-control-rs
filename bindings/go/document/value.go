// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package document

import (
	"encoding/json"
	"fmt"
	"log/slog"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

// Type is the type of a [Value].
type Type string

// The types of a value.
const (
	Null    Type = "null"
	Flag    Type = "flag"
	Integer Type = "integer"
	Number  Type = "number"
	Text    Type = "text"
	Address Type = "address"
	Time    Type = "time"
	List    Type = "list"
	Map     Type = "map"
	// Block is a block of the document, or a link to one.
	Block Type = "block"
	// Device is an object of the device.
	Device Type = "device"
	// JSON is a value for which the engine publishes no type.
	JSON Type = "json"
)

// Value is a value of a property that can have values of some types. A method
// for a type returns false for a value of another type.
type Value struct {
	source *source
	data   *data
}

// Type returns the type.
func (value Value) Type() Type {
	if value.data == nil {
		return Null
	}
	return value.data.kind
}

// Secret is true for a secret. String does not show it.
func (value Value) Secret() bool { return value.data != nil && value.data.secret }

// Text returns the value as text, also for a number, an address, a time, and
// the path of a block or of an object of the device. It also returns a secret.
func (value Value) Text() string {
	if value.data == nil {
		return ""
	}
	return value.data.text
}

// Flag returns the value of a flag.
func (value Value) Flag() (flag, ok bool) {
	return value.Text() == "true", value.Type() == Flag
}

// Integer returns a whole number.
func (value Value) Integer() (int64, bool) {
	if value.Type() != Integer {
		return 0, false
	}
	return value.data.integer, true
}

// Number returns a number, also a whole one.
func (value Value) Number() (float64, bool) {
	if value.Type() != Integer && value.Type() != Number {
		return 0, false
	}
	return value.data.number, true
}

// Network returns an address, with its prefix if it has one.
func (value Value) Network() (model.Network, bool) {
	if value.Type() != Address {
		return model.Network{}, false
	}
	network, err := model.ParseNetwork(value.data.text)
	return network, err == nil
}

// Time returns a time.
func (value Value) Time() (time.Time, bool) {
	if value.Type() != Time {
		return time.Time{}, false
	}
	return time.Unix(value.data.integer, value.data.nanoseconds).UTC(), true
}

// List returns the items of a list.
func (value Value) List() ([]Value, bool) {
	if value.Type() != List {
		return nil, false
	}
	return value.items(), true
}

// Map returns the values of a map by their names.
func (value Value) Map() (map[string]Value, bool) {
	if value.Type() != Map {
		return nil, false
	}
	found := make(map[string]Value, len(value.data.items))
	for index, item := range value.items() {
		found[value.data.names[index]] = item
	}
	return found, true
}

func (value Value) items() []Value {
	items := make([]Value, len(value.data.items))
	for index := range items {
		items[index] = Value{value.source, &value.data.items[index]}
	}
	return items
}

// Object returns the block. To get the block as one class, use a type switch or
// [As].
func (value Value) Object() (Object, bool) {
	if value.Type() != Block {
		return nil, false
	}
	return value.source.object(value.data.text)
}

// Device returns the object of the device that the value names.
func (value Value) Device() (DeviceLink, bool) {
	if value.Type() != Device {
		return DeviceLink{}, false
	}
	return DeviceLink{value.data.text, value.data.names, value.data.address}, true
}

// JSON returns the JSON of a value for which the engine publishes no type.
func (value Value) JSON() (json.RawMessage, bool) {
	if value.Type() != JSON {
		return nil, false
	}
	return value.data.json, true
}

// String returns the text, without the value of a secret.
func (value Value) String() string {
	switch value.Type() {
	case List, Map:
		if items := value.items(); value.data.kind == List {
			return fmt.Sprint(items)
		}
		found, _ := value.Map()
		return fmt.Sprint(found)
	case JSON:
		// Such a value can have a secret that nobody declares.
		return "(JSON)"
	case Block:
		if object, ok := value.Object(); ok {
			return object.String()
		}
	}
	if value.Secret() {
		return "(secret)"
	}
	return value.Text()
}

// GoString keeps a secret out of %#v.
func (value Value) GoString() string { return "document.Value(" + value.String() + ")" }

// LogValue keeps a secret out of a log.
func (value Value) LogValue() slog.Value { return slog.StringValue(value.String()) }

// failure returns the error of the value, or of an item of it. An item that is
// a link has its own error.
func (value Value) failure() error {
	if value.data == nil {
		return nil
	}
	if value.data.err != nil {
		return value.data.err
	}
	for _, item := range value.items() {
		if item.data.isLink {
			continue
		}
		if err := item.failure(); err != nil {
			return err
		}
	}
	return nil
}

// DeviceLink is an object of the device that a document names with its path.
type DeviceLink struct {
	// Path is the full path, such as /Common/http, or the ID of an object that
	// has no path.
	Path string
	// Kinds are the kinds that the object can have. The kind ltm/monitor/* is
	// each monitor. It is empty if the types do not say.
	Kinds []string
	// Address is the address in the REST service, if the document names the
	// object with one.
	Address string
}

// String returns the path.
func (link DeviceLink) String() string { return link.Path }

// Find returns the object in a view of the device, without I/O. The error tells
// if the load did not read a kind that the object can have, or if the device
// does not have the object.
func (link DeviceLink) Find(view *native.View) (objects.Object, error) {
	found, err := view.Named(link.Kinds, link.Path)
	if err != nil {
		return nil, err
	}
	return objects.Find(view, found.Key())
}

// Link is a link of a document. It leads to a block of the document, to an
// object of the device, or to a word such as none. T is the class of the block.
type Link[T Object] struct {
	value Value
	err   error
}

// Object returns the block. The error is [objects.ErrNotSet] for a link that is
// not set. It has the code bigip.document.type for a link to something else.
func (link Link[T]) Object() (T, error) {
	var zero T
	value, err := link.Value()
	if err != nil {
		return zero, err
	}
	if object, ok := value.Object(); ok {
		if found, ok := As[T](object); ok {
			return found, nil
		}
	}
	return zero, invalid("bigip.document.type", "the link leads to "+value.String()+", which is no "+className[T]()+" of the document")
}

// Device returns the object of the device, for a link that leads to one.
func (link Link[T]) Device() (DeviceLink, bool) { return link.value.Device() }

// Word returns the word in the place of a link, such as none.
func (link Link[T]) Word() (string, bool) {
	return link.value.Text(), link.err == nil && link.value.Type() == Text
}

// Name returns the name that the document gives. It is empty if the link is not
// set.
func (link Link[T]) Name() string {
	switch {
	case link.value.data == nil:
		return ""
	case link.value.data.isLink:
		return link.value.data.name
	}
	return link.value.Text()
}

// Value returns what the link leads to, of any type.
func (link Link[T]) Value() (Value, error) {
	if link.err != nil {
		return Value{}, link.err
	}
	return link.value, link.value.failure()
}

// String returns the name.
func (link Link[T]) String() string { return link.Name() }

func (link *Link[T]) set(value Value) { link.value = value }

func invalid(code, message string) error {
	return &bigip.Error{Code: code, Class: bigip.ClassInvalid, Message: message}
}

// data is a value in the reply of the library.
type data struct {
	kind        Type
	text        string
	integer     int64
	number      float64
	nanoseconds int64
	items       []data
	// names are the names of the items of a map, or the kinds of an object of
	// the device.
	names   []string
	address string
	json    json.RawMessage
	secret  bool
	// name is the name of a link.
	name   string
	isLink bool
	err    error
}

func (value *data) UnmarshalJSON(text []byte) error {
	switch text[0] {
	case 'n':
		value.kind = Null
	case 't', 'f':
		value.kind, value.text = Flag, string(text)
	case '"':
		value.kind = Text
		return json.Unmarshal(text, &value.text)
	case '[':
		value.kind = List
		return json.Unmarshal(text, &value.items)
	case '{':
		return value.form(text)
	default:
		value.kind, value.text = Number, string(text)
		if err := json.Unmarshal(text, &value.number); err != nil {
			return err
		}
		if json.Unmarshal(text, &value.integer) == nil {
			value.kind = Integer
		}
	}
	return nil
}

func (value *data) form(text []byte) error {
	var form struct {
		Is          string          `json:"is"`
		Text        string          `json:"text"`
		Name        string          `json:"name"`
		Path        string          `json:"path"`
		Kinds       []string        `json:"kinds"`
		Address     string          `json:"address"`
		Seconds     int64           `json:"seconds"`
		Nanoseconds int64           `json:"nanoseconds"`
		Error       string          `json:"error"`
		To          json.RawMessage `json:"to"`
		Value       json.RawMessage `json:"value"`
		Entries     entries         `json:"entries"`
	}
	if err := json.Unmarshal(text, &form); err != nil {
		return err
	}
	switch form.Is {
	case "nothing":
		value.kind = Null
	case "address":
		value.kind, value.text = Address, form.Text
	case "time":
		value.kind, value.text = Time, form.Text
		value.integer, value.nanoseconds = form.Seconds, form.Nanoseconds
	case "object":
		value.kind, value.text = Block, form.Path
	case "device":
		value.kind, value.text, value.names, value.address = Device, form.Path, form.Kinds, form.Address
	case "json":
		value.kind, value.json = JSON, form.Value
	case "map":
		value.kind, value.names, value.items = Map, form.Entries.names, form.Entries.items
	case "secret":
		if err := value.UnmarshalJSON(form.Value); err != nil {
			return err
		}
		value.secret = true
	case "link":
		if err := value.UnmarshalJSON(form.To); err != nil {
			return err
		}
		value.isLink, value.name = true, form.Name
	case "error":
		value.kind, value.err = Null, problem(form.Error, form.Text)
	default:
		return fmt.Errorf("a value of the unknown form %q", form.Is)
	}
	return nil
}

func problem(kind, text string) error {
	switch kind {
	case "missing":
		return invalid("bigip.document.missing", text)
	case "no_object":
		return &bigip.Error{Code: "bigip.document.no-object", Class: bigip.ClassNotFound, Message: text}
	}
	return invalid("bigip.document.type", text)
}

// entries are named values in the order of the document.
type entries struct {
	names []string
	items []data
}

func (list *entries) UnmarshalJSON(text []byte) error {
	var pairs [][2]json.RawMessage
	if err := json.Unmarshal(text, &pairs); err != nil {
		return err
	}
	list.names, list.items = make([]string, len(pairs)), make([]data, len(pairs))
	for index, pair := range pairs {
		if err := json.Unmarshal(pair[0], &list.names[index]); err != nil {
			return err
		}
		if err := json.Unmarshal(pair[1], &list.items[index]); err != nil {
			return err
		}
	}
	return nil
}
