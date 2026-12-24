// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package objects

import (
	"fmt"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// Editor holds the edits. A [native.Transaction] is one.
type Editor interface {
	Set(key native.Key, path []string, value native.Value) error
	Clear(key native.Key, path []string) error
	Secret(key native.Key, path []string, token secret.SecretToken) error
	Delete(key native.Key) error
	// Fail stops the transaction with the first error of an edit.
	Fail(err error)
}

// edit is the edit of one object or of one of its parts. An edit does no I/O.
// Its first error stops the transaction, whose Preview and Commit return it.
type edit struct {
	tx   Editor
	key  native.Key
	path []string
}

func editOf(tx Editor, target Target) edit { return edit{tx: tx, key: target.NativeKey()} }

// NativeKey returns the kind and the name of the object. An edit of a part
// returns the key of its object.
func (edit edit) NativeKey() native.Key { return edit.key }

func (edit edit) at(field string) []string {
	return append(slices.Clone(edit.path), field)
}

func (edit edit) check(err error) {
	if err != nil {
		edit.tx.Fail(err)
	}
}

func (edit edit) refuse(field, reason string) {
	edit.tx.Fail(invalid("bigip.edit.value", edit.key.String()+" "+field+": "+reason))
}

func (edit edit) set(field string, value native.Value) {
	edit.check(edit.tx.Set(edit.key, edit.at(field), value))
}

func (edit edit) clear(field string) { edit.check(edit.tx.Clear(edit.key, edit.at(field))) }

func (edit edit) secret(field string, token secret.SecretToken) {
	edit.check(edit.tx.Secret(edit.key, edit.at(field), token))
}

func (edit edit) toggle(field string, value bool, on, off string) {
	if value {
		edit.set(field, native.Text(on))
	} else {
		edit.set(field, native.Text(off))
	}
}

func (edit edit) number(field string, value Number) {
	if integer, ok := value.Int(); ok {
		edit.set(field, native.Integer(integer))
	} else {
		edit.set(field, native.Text(value.word))
	}
}

func (edit edit) time(field string, value time.Time) {
	edit.set(field, native.Integer(value.Unix()))
}

func (edit edit) word(field, value string, known bool) {
	if !known {
		edit.refuse(field, value+" is not a word of the field")
		return
	}
	edit.set(field, native.Text(value))
}

// named returns the name of the target of a link. No kinds is any kind.
func (edit edit) named(field string, target Target, kinds []string) (string, bool) {
	if target == nil {
		edit.refuse(field, "the target is nil")
		return "", false
	}
	key := target.NativeKey()
	if key.Name == "" {
		edit.refuse(field, "the target has no name")
		return "", false
	}
	if len(kinds) != 0 && !slices.Contains(kinds, key.Kind) {
		edit.refuse(field, "it takes "+strings.Join(kinds, " or ")+", and not "+key.Kind)
		return "", false
	}
	return key.Name, true
}

func (edit edit) link(field string, target Target, kinds ...string) {
	if name, ok := edit.named(field, target, kinds); ok {
		edit.set(field, native.Text(name))
	}
}

func (edit edit) links(field string, targets []Target, kinds ...string) {
	items := make([]native.Value, len(targets))
	for index, target := range targets {
		name, ok := edit.named(field, target, kinds)
		if !ok {
			return
		}
		items[index] = native.Text(name)
	}
	edit.set(field, native.List(items...))
}

// setList sets a list. The function gives the value of an item, or false for an
// item that the field does not take.
func setList[T any](edit edit, field string, values []T, value func(T) (native.Value, bool)) {
	items := make([]native.Value, len(values))
	for index, item := range values {
		found, ok := value(item)
		if !ok {
			edit.refuse(field, fmt.Sprintf("%v is not a word of the field", item))
			return
		}
		items[index] = found
	}
	edit.set(field, native.List(items...))
}

func textValue[T ~string](item T) (native.Value, bool) { return native.Text(string(item)), true }

func itemValue[T fmt.Stringer](item T) (native.Value, bool) {
	text := item.String()
	if integer, err := strconv.ParseInt(text, 10, 64); err == nil {
		return native.Integer(integer), true
	}
	return native.Text(text), true
}

func knownValue[T interface {
	~string
	Known() bool
}](item T) (native.Value, bool) {
	return native.Text(string(item)), item.Known()
}

// linkTo sets a link to an object of one kind.
func linkTo[T Object](edit edit, field string, target Named[T]) {
	if target == nil {
		edit.refuse(field, "the target is nil")
		return
	}
	edit.link(field, target.Ref())
}

// linksTo sets the links to objects of one kind.
func linksTo[T Object](edit edit, field string, targets []Named[T]) {
	refs := make([]Target, len(targets))
	for index, target := range targets {
		if target != nil {
			refs[index] = target.Ref()
		}
	}
	edit.links(field, refs)
}

const memberKind = "ltm/pool/members"

// full returns the full name of a part. A member without a partition is in the
// partition of its pool.
func (edit edit) full(kind, name string) string {
	if kind != memberKind || strings.HasPrefix(name, "/") {
		return name
	}
	partition := "Common"
	if parts := strings.Split(edit.key.Name, "/"); len(parts) > 1 {
		partition = parts[1]
	}
	return "/" + partition + "/" + name
}

func (edit edit) part(field, kind, name string) edit {
	edit.path = append(edit.at(field), edit.full(kind, name))
	return edit
}

func (edit edit) remove(kind, name string) {
	edit.check(edit.tx.Delete(edit.key.Part(kind, edit.full(kind, name))))
}
