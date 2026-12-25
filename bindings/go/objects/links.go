// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package objects

import (
	"iter"
	"strconv"
	"strings"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

// Link is one link with its state. A link to an object that the view does not
// have shows its name and the reason.
type Link[T Object] struct {
	view *native.View
	from native.Key
	link native.Link
	err  error
}

// Name returns the full path of the target, also of one that the view does not
// have. The error is [ErrNotSet] for a link that is not set, or the reason why
// no driver could read the field.
func (link Link[T]) Name() (string, error) {
	if link.err != nil {
		return "", link.err
	}
	if link.link.Reason == native.NotConfigured {
		return "", &notSetError{link.from, link.link.Field}
	}
	return link.link.Name, nil
}

// Reason tells why the link leads to no object. It is empty for a link to an
// object, and for a field that no driver could read.
func (link Link[T]) Reason() native.Reason { return link.link.Reason }

// Get returns the object, or the error of the link.
func (link Link[T]) Get() (T, error) {
	var zero T
	switch {
	case link.err != nil:
		return zero, link.err
	case link.link.Reason == native.NotConfigured:
		return zero, &notSetError{link.from, link.link.Field}
	case link.link.Err != nil:
		return zero, link.link.Err
	case link.link.Object == nil:
		return zero, invalid("bigip.view.not-loaded", "the load did not read "+link.link.Name)
	}
	found := typed(node{link.view, link.link.Object})
	object, ok := found.(T)
	if !ok {
		return zero, invalid("bigip.view.kind", found.String()+" has another kind than the field permits")
	}
	return object, nil
}

// String returns the name, and the reason of a link that leads to no object.
func (link Link[T]) String() string {
	if link.link.Reason == "" {
		return link.link.Name
	}
	return strings.TrimSpace(link.link.Name + " (" + string(link.link.Reason) + ")")
}

// linkOf returns the only link of a field.
func linkOf[T Object](object node, field string) Link[T] {
	if object.view == nil {
		return Link[T]{err: noObject()}
	}
	links, err := object.view.Links(object.facts, field, "", "")
	if err != nil {
		return Link[T]{err: err}
	}
	if len(links) == 0 {
		return Link[T]{from: object.NativeKey(), link: native.Link{Field: field, Reason: native.NotConfigured}}
	}
	return Link[T]{view: object.view, from: object.NativeKey(), link: links[0]}
}

// Links are the links of a field, in the order of the device. A link to an
// object that the view does not have does not hide the others: it has its own
// error.
type Links[T Object] struct {
	from           node
	field, through string
	kind           string
}

func linksOf[T Object](object node, field, through string) Links[T] {
	return Links[T]{from: object, field: field, through: through}
}

// Of returns the links to objects of one kind:
//
//	objects.Of[objects.LTMProfileClientSSL](server.Profiles())
//
// It leaves out each object of another kind. It keeps a link that leads to no
// object if the object could be of the kind.
func Of[K Type, T Object](links Links[T]) Links[K] {
	return Links[K]{links.from, links.field, links.through, kindOf[K]()}
}

// States returns each link with its state.
func (links Links[T]) States() ([]Link[T], error) {
	if links.from.view == nil {
		return nil, noObject()
	}
	found, err := links.from.view.Links(links.from.facts, links.field, links.through, links.kind)
	if err != nil {
		return nil, err
	}
	states := make([]Link[T], len(found))
	for index, link := range found {
		states[index] = Link[T]{view: links.from.view, from: links.from.NativeKey(), link: link}
	}
	return states, nil
}

// All ranges over the objects, each with the error of its link. If no driver
// could read the field, the only pair has that error.
//
//	for profile, err := range server.Profiles().All() {
func (links Links[T]) All() iter.Seq2[T, error] {
	return func(yield func(T, error) bool) {
		states, err := links.States()
		if err != nil {
			var zero T
			yield(zero, err)
			return
		}
		for _, link := range states {
			if !yield(link.Get()) {
				return
			}
		}
	}
}

// Slice returns every object, or the first error.
func (links Links[T]) Slice() ([]T, error) {
	var objects []T
	for object, err := range links.All() {
		if err != nil {
			return nil, err
		}
		objects = append(objects, object)
	}
	return objects, nil
}

// Names returns the full path of each target, also of one that the view does
// not have.
func (links Links[T]) Names() ([]string, error) {
	states, err := links.States()
	if err != nil {
		return nil, err
	}
	names := make([]string, len(states))
	for index, link := range states {
		names[index] = link.link.Name
	}
	return names, nil
}

// Parts are the parts of an object by name, such as the members of a pool.
type Parts[T Type] struct {
	view  *native.View
	parts []*native.Observation
}

func partsOf[T Type](object node, field string) (Parts[T], error) {
	if object.facts == nil {
		return Parts[T]{}, noObject()
	}
	kind := kindOf[T]()
	if err := object.view.PartsError(object.facts, field, kind); err != nil {
		return Parts[T]{}, err
	}
	// A map of nested blocks has the same form as the parts.
	found := Parts[T]{view: object.view, parts: object.facts.Blocks(field)}
	for _, part := range object.facts.Parts() {
		if part.Observation.Key().Kind == kind {
			found.parts = append(found.parts, part.Observation)
		}
	}
	return found, nil
}

// blocksOf returns the nested blocks of a field, in the order of the device.
func blocksOf[T Type](object node, field string) ([]T, error) {
	parts, err := partsOf[T](object, field)
	if err != nil {
		return nil, err
	}
	blocks := make([]T, 0, parts.Len())
	for _, block := range parts.All() {
		blocks = append(blocks, block)
	}
	return blocks, nil
}

// blockOf returns the one nested block of a field.
func blockOf[T Type](object node, field string) (T, error) {
	blocks, err := blocksOf[T](object, field)
	if err == nil && len(blocks) == 0 {
		err = &notSetError{object.NativeKey(), field}
	}
	if err != nil {
		var zero T
		return zero, err
	}
	return blocks[0], nil
}

// Len returns the number of parts.
func (parts Parts[T]) Len() int { return len(parts.parts) }

// All ranges over the parts with their names, in the order of the names.
func (parts Parts[T]) All() iter.Seq2[string, T] {
	return func(yield func(string, T) bool) {
		for _, part := range parts.parts {
			if !yield(part.Key().Name, T(struct{ node }{node{parts.view, part}})) {
				return
			}
		}
	}
}

// Get returns the part of a name.
func (parts Parts[T]) Get(name string) (T, bool) {
	for _, part := range parts.parts {
		if part.Key().Name == name {
			return T(struct{ node }{node{parts.view, part}}), true
		}
	}
	var zero T
	return zero, false
}

// LinkOrWord is the value of a field that has a link to an object, or a word in
// its place, such as automap.
type LinkOrWord[T Object] struct {
	word   string
	object T
}

// Word returns the word. It is false for a link to an object.
func (value LinkOrWord[T]) Word() (string, bool) { return value.word, value.word != "" }

// Object returns the object. It is false for a word.
func (value LinkOrWord[T]) Object() (T, bool) { return value.object, value.word == "" }

func linkOrWord[T Object](object node, field string) (LinkOrWord[T], error) {
	link := linkOf[T](object, field)
	if link.Reason() == native.NotConfigured {
		word, err := text(object, field)
		if err != nil {
			return LinkOrWord[T]{}, err
		}
		if word == "none" {
			return LinkOrWord[T]{}, &notSetError{object.NativeKey(), field}
		}
		return LinkOrWord[T]{word: word}, nil
	}
	found, err := link.Get()
	return LinkOrWord[T]{object: found}, err
}

// MonitorRule tells which monitors must succeed.
type MonitorRule struct {
	text     string
	monitors Links[Object]
}

func monitorRule(object node, field string) (MonitorRule, error) {
	rule, err := text(object, field)
	return MonitorRule{rule, linksOf[Object](object, field, "")}, err
}

// AllMonitors returns the rule that every monitor must succeed.
func AllMonitors(monitors ...Target) MonitorRule {
	return MonitorRule{text: strings.Join(names(monitors), " and ")}
}

// AtLeast returns the rule that a number of the monitors must succeed.
func AtLeast(minimum int, monitors ...Target) MonitorRule {
	return MonitorRule{text: "min " + strconv.Itoa(minimum) + " of { " + strings.Join(names(monitors), " ") + " }"}
}

// DefaultMonitors returns the rule that a member or a node uses the monitors of
// its pool or of the default of the device.
func DefaultMonitors() MonitorRule { return MonitorRule{text: "default"} }

// Monitors returns the monitors of a rule that a view gave.
func (rule MonitorRule) Monitors() Links[Object] { return rule.monitors }

// Minimum returns the number of monitors that must succeed. It is false for a
// rule that every monitor must succeed, and for the default.
func (rule MonitorRule) Minimum() (int, bool) {
	words := strings.Fields(rule.text)
	if len(words) < 3 || words[0] != "min" || words[2] != "of" {
		return 0, false
	}
	minimum, err := strconv.Atoi(words[1])
	return minimum, err == nil
}

// IsDefault is true if the rule is the default of the pool or of the device.
func (rule MonitorRule) IsDefault() bool { return rule.text == "default" }

// String returns the rule in the syntax of tmsh, such as
// /Common/http and /Common/tcp.
func (rule MonitorRule) String() string { return rule.text }

func names(targets []Target) []string {
	names := make([]string, len(targets))
	for index, target := range targets {
		names[index] = target.NativeKey().Name
	}
	return names
}
