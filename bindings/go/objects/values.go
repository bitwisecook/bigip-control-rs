// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package objects

import (
	"fmt"
	"strconv"
	"strings"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// Number is an integer, or a word in its place, such as indefinite.
type Number struct {
	integer int64
	word    string
}

// Int returns an integer.
func Int(integer int64) Number { return Number{integer: integer} }

// Word returns a word in place of an integer.
func Word(word string) Number { return Number{word: word} }

// Int returns the integer. It is false for a word.
func (number Number) Int() (int64, bool) { return number.integer, number.word == "" }

// Word returns the word. It is false for an integer.
func (number Number) Word() (string, bool) { return number.word, number.word != "" }

// String returns the integer or the word.
func (number Number) String() string {
	if number.word != "" {
		return number.word
	}
	return strconv.FormatInt(number.integer, 10)
}

// value returns the value of a field that is set.
func value(object node, field string) (native.Value, error) {
	if object.facts == nil {
		return native.Value{}, noObject()
	}
	if found, ok := object.facts.Field(field); ok && found.State == native.Known && !found.Value.IsNull() {
		return found.Value, nil
	}
	if err := object.view.FieldError(object.facts, field); err != nil {
		return native.Value{}, err
	}
	return native.Value{}, &notSetError{object.NativeKey(), field}
}

func plain(value native.Value) string {
	if text, ok := value.Text(); ok {
		return text
	}
	return value.String()
}

// ValueOrText is an item of a list, or a text that is not such a value, such as
// ALL between networks.
type ValueOrText[T fmt.Stringer] struct {
	value  T
	text   string
	isText bool
}

// OfValue returns a value for a list.
func OfValue[T fmt.Stringer](value T) ValueOrText[T] { return ValueOrText[T]{value: value} }

// OfText returns a text in place of a value.
func OfText[T fmt.Stringer](text string) ValueOrText[T] {
	return ValueOrText[T]{text: text, isText: true}
}

// Value returns the value. It is false for a text.
func (item ValueOrText[T]) Value() (T, bool) { return item.value, !item.isText }

// Text returns the text. It is false for a value.
func (item ValueOrText[T]) Text() (string, bool) { return item.text, item.isText }

// String returns the text of the item, as the device writes it.
func (item ValueOrText[T]) String() string {
	if item.isText {
		return item.text
	}
	return item.value.String()
}

func asWord[T ~string](text string) T { return T(text) }

func asNumber(text string) Number {
	if integer, err := strconv.ParseInt(text, 10, 64); err == nil {
		return Int(integer)
	}
	return Word(text)
}

func orText[T fmt.Stringer](parse func(string) (T, error)) func(string) ValueOrText[T] {
	return func(text string) ValueOrText[T] {
		if value, err := parse(text); err == nil {
			return OfValue(value)
		}
		return OfText[T](text)
	}
}

// list returns the items of a field. One word is a list with one item.
func list[T any](object node, field string, item func(string) T) ([]T, error) {
	found, err := value(object, field)
	if err != nil {
		return nil, err
	}
	values := found.Items()
	if text := plain(found); found.Kind() != native.ListValue && text != "" && text != "none" {
		values = []native.Value{found}
	}
	items := make([]T, len(values))
	for index, value := range values {
		items[index] = item(plain(value))
	}
	return items, nil
}

func text(object node, field string) (string, error) {
	found, err := value(object, field)
	if err != nil {
		return "", err
	}
	return plain(found), nil
}

// read converts the text of a field.
func read[T any](object node, field string, parse func(string) (T, error)) (T, error) {
	found, err := text(object, field)
	if err != nil {
		var zero T
		return zero, err
	}
	parsed, err := parse(found)
	if err != nil {
		var zero T
		return zero, invalid("bigip.view.not-recognised", object.String()+" "+field+": "+found+" does not fit the field")
	}
	return parsed, nil
}

func integer(object node, field string) (int64, error) {
	return read(object, field, func(text string) (int64, error) { return strconv.ParseInt(text, 10, 64) })
}

func number(object node, field string) (Number, error) {
	return read(object, field, func(text string) (Number, error) {
		return asNumber(text), nil
	})
}

func flag(object node, field string) (bool, error) {
	return read(object, field, func(text string) (bool, error) {
		switch strings.ToLower(text) {
		case "true", "yes", "enabled", "enable", "1":
			return true, nil
		}
		return false, nil
	})
}

func moment(object node, field string) (time.Time, error) {
	seconds, err := integer(object, field)
	if err != nil {
		return time.Time{}, err
	}
	return time.Unix(seconds, 0).UTC(), nil
}

func address(object node, field string) (model.Address, error) {
	return read(object, field, model.ParseAddress)
}

func destination(object node, field string) (model.Destination, error) {
	return read(object, field, func(text string) (model.Destination, error) {
		// The name of a virtual address has its partition before it.
		return model.ParseDestination(text[strings.LastIndexByte(text, '/')+1:])
	})
}

func probeTarget(object node, field string) (model.ProbeTarget, error) {
	return read(object, field, model.ParseProbeTarget)
}

func network(object node, field string) (model.Network, error) {
	return read(object, field, model.ParseNetwork)
}

func word[T ~string](object node, field string) (T, error) {
	found, err := text(object, field)
	return T(found), err
}

// Matches is true if the key belongs to the certificate: both have the same
// public key. It returns an error if the source does not give one of the two
// public keys, for example for a key with a passphrase.
func (certificate SysFileSSLCert) Matches(key SysFileSSLKey) (bool, error) {
	if certificate.view == nil || key.view == nil {
		return false, noObject()
	}
	return certificate.view.IsPair(certificate.facts, key.view, key.facts)
}
