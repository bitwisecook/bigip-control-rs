// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
)

var (
	// ErrNotConfigured means that the field has no value.
	ErrNotConfigured = errors.New("not configured")
	// ErrNotFound means that the view contains all objects of the kind, and
	// none has that name.
	ErrNotFound = errors.New("not found")
	// ErrNotLoaded means that the view does not contain the object. The load
	// did not read it, or the account cannot see it.
	ErrNotLoaded = errors.New("not loaded")
	// ErrOtherView means that an object belongs to another view. Use View.Get
	// to find it in the correct one.
	ErrOtherView = errors.New("the object is from another view")
)

// ObjectRef is the kind, name and parent of an object. It does not depend on a
// view, and you can use it as a map key. Parent is the text of another
// ObjectRef, or empty.
type ObjectRef struct {
	Kind   string
	Name   string
	Parent string
}

// String returns a form for people, such as "ltm pool /Common/web" or "ltm pool
// /Common/web members /Common/web1:80".
func (ref ObjectRef) String() string {
	text := ref.Kind
	var parent ObjectRef
	if ref.Parent != "" && parent.UnmarshalText([]byte(ref.Parent)) == nil {
		own := strings.TrimPrefix(ref.Kind, parent.Kind)
		text = parent.String() + " " + strings.TrimLeft(own, " ")
	}
	switch {
	case ref.Name == "":
		return text
	case strings.Contains(ref.Name, " "):
		return text + ` "` + ref.Name + `"`
	default:
		return text + " " + ref.Name
	}
}

// MarshalText returns an exact form, for a JSON key or another process. It is a
// JSON list, because a name can contain spaces.
func (ref ObjectRef) MarshalText() ([]byte, error) {
	parts := []string{ref.Kind, ref.Name}
	if ref.Parent != "" {
		parts = append(parts, ref.Parent)
	}
	return json.Marshal(parts)
}

// UnmarshalText reads the form that MarshalText writes.
func (ref *ObjectRef) UnmarshalText(text []byte) error {
	var parts []string
	if err := json.Unmarshal(text, &parts); err != nil {
		return err
	}
	if len(parts) < 2 || len(parts) > 3 {
		return fmt.Errorf("%s is not an object reference", text)
	}
	*ref = ObjectRef{Kind: parts[0], Name: parts[1]}
	if len(parts) == 3 {
		ref.Parent = parts[2]
	}
	return nil
}

func (ref ObjectRef) key() string {
	text, _ := ref.MarshalText() // A list of strings always has a JSON form.
	return string(text)
}

// LinkError reports a link or a name that does not lead to an object. Use
// errors.Is to compare it with ErrNotConfigured, ErrNotFound or ErrNotLoaded.
type LinkError struct {
	// Object holds the link. It is empty after a search by name.
	Object ObjectRef
	// Field is the catalogue name of the field. After a search by name, it is
	// the kind.
	Field string
	// Target is the name in the link, or empty if the field has no value.
	Target string
	// Reason is ErrNotConfigured, ErrNotFound or ErrNotLoaded.
	Reason error
}

func (err *LinkError) Error() string {
	text := err.Field
	if err.Object.Kind != "" {
		text = err.Object.String() + " " + text
	}
	if err.Target != "" {
		text += " -> " + err.Target
	}
	return text + ": " + err.Reason.Error()
}

// Unwrap returns Reason.
func (err *LinkError) Unwrap() error { return err.Reason }

type linkRecord struct {
	Field  string `json:"field"`
	To     *int   `json:"to"`
	Name   string `json:"name"`
	Reason string `json:"reason"`
	InText bool   `json:"in_text"`
}

func (link linkRecord) reason() error {
	if link.Reason == "not_found" {
		return ErrNotFound
	}
	return ErrNotLoaded
}

type record struct {
	Kind        string                     `json:"kind"`
	Name        string                     `json:"name"`
	Parent      *int                       `json:"parent"`
	Values      map[string]json.RawMessage `json:"values"`
	Links       []linkRecord               `json:"links"`
	Destination json.RawMessage            `json:"destination"`
	UsersKnown  bool                       `json:"users_known"`
}

// Object is a BIG-IP object of any kind. Use a type switch to select by kind. A
// kind that has no type of its own is a GenericObject.
//
// An object is a position in its view. Two objects are equal if they are the
// same object in the same view.
type Object interface {
	// Kind is the kind of the object, such as "ltm pool".
	Kind() string
	// Name is the full name. It is empty for an object that has none.
	Name() string
	// Ref is the identity of the object, for use in another view.
	Ref() ObjectRef
	// Parent is the object that contains this one. The second result is false
	// if there is none.
	Parent() (Object, bool)
	// UsedBy lists the objects in the view that use this one. See UsersKnown.
	UsedBy() []Use
	// UsersKnown reports if the view contains all the objects that can use this
	// one. If it is false, an empty UsedBy does not prove that the object is
	// unused.
	UsersKnown() bool
	// IsSet reports if a field has a value or a link. Use the catalogue name of
	// the field, such as "default-pool".
	IsSet(field string) bool
	fmt.Stringer

	position() object
}

// Use is one use of an object.
type Use struct {
	// Object is the object that uses the other one.
	Object Object
	// Field is the catalogue name of the field that holds the link.
	Field string
	// InText means that the name is in code, or in a field that the catalogue
	// does not describe. It can be there by chance.
	InText bool
}

// holder finds the data for a position. A view holds its own objects, and a
// draft holds the objects that it added.
type holder interface {
	record(at int) *record
	ref(at int) ObjectRef
	open(at int) Object
	usedBy(at int) []Use
}

type object struct {
	holder holder
	at     int
}

var noRecord record

func (o object) position() object { return o }

func (o object) record() *record {
	if o.holder == nil {
		return &noRecord
	}
	return o.holder.record(o.at)
}

func (o object) Kind() string { return o.record().Kind }
func (o object) Name() string { return o.record().Name }

func (o object) Ref() ObjectRef {
	if o.holder == nil {
		return ObjectRef{}
	}
	return o.holder.ref(o.at)
}

func (o object) String() string { return o.Ref().String() }

func (o object) Parent() (Object, bool) {
	parent := o.record().Parent
	if parent == nil {
		return nil, false
	}
	return o.holder.open(*parent), true
}

func (o object) UsedBy() []Use {
	if o.holder == nil {
		return nil
	}
	return o.holder.usedBy(o.at)
}

func (o object) UsersKnown() bool { return o.record().UsersKnown }

func (o object) IsSet(field string) bool {
	if _, ok := o.record().Values[field]; ok {
		return true
	}
	return len(o.stored(field)) > 0
}

func (o object) stored(field string) []linkRecord {
	var found []linkRecord
	for _, link := range o.record().Links {
		if link.Field == field && !link.InText {
			found = append(found, link)
		}
	}
	return found
}

func (o object) follow(link linkRecord) (Object, error) {
	if link.To == nil {
		return nil, &LinkError{Object: o.Ref(), Field: link.Field, Target: link.Name, Reason: link.reason()}
	}
	return o.holder.open(*link.To), nil
}

// LinkState is one link as it is configured.
type LinkState struct {
	// Target is the full name in the link.
	Target string
	// Err says why the link does not lead to an object. It is nil if the link
	// is good.
	Err error
}

func (o object) states(field string) []LinkState {
	var found []LinkState
	for _, link := range o.stored(field) {
		state := LinkState{Target: link.Name}
		if target, err := o.follow(link); err != nil {
			state.Err = err
		} else {
			state.Target = target.Name()
		}
		found = append(found, state)
	}
	return found
}

func linked[T Object](o object, field string) (T, error) {
	var none T
	links := o.stored(field)
	if len(links) == 0 {
		return none, &LinkError{Object: o.Ref(), Field: field, Reason: ErrNotConfigured}
	}
	target, err := o.follow(links[0])
	if err != nil {
		return none, err
	}
	return typed[T](target, field)
}

func allLinked[T Object](o object, field string) ([]T, error) {
	var found []T
	for _, link := range o.stored(field) {
		target, err := o.follow(link)
		if err != nil {
			return nil, err
		}
		each, err := typed[T](target, field)
		if err != nil {
			return nil, err
		}
		found = append(found, each)
	}
	return found, nil
}

func typed[T Object](target Object, field string) (T, error) {
	found, ok := target.(T)
	if !ok {
		return found, fmt.Errorf("%s leads to %s, which has an unexpected kind", field, target)
	}
	return found, nil
}

// value returns zero if the field has no value or a value of another type. The
// check function reports the second case.
func value[T any](o object, field string) T {
	var read T
	if stored, ok := o.record().Values[field]; ok && json.Unmarshal(stored, &read) != nil {
		var zero T
		return zero
	}
	return read
}

// check reports a value that the type cannot hold.
func check[T any](o object, field string) error {
	stored, ok := o.record().Values[field]
	var read T
	if !ok || json.Unmarshal(stored, &read) == nil {
		return nil
	}
	return fmt.Errorf("%s %s is not recognised: %s", o, field, stored)
}

// GenericObject is an object of a kind that has no type of its own.
type GenericObject struct{ object }

// View holds the objects from one load. It never changes, thus many goroutines
// can read it.
type View struct {
	client    Client
	authority string
	whole     bool
	proved    map[string]bool
	objects   []*record
	index     map[ObjectRef]int
	refs      []ObjectRef
	parts     map[int][]int
	users     map[int][]Use
	// message is the view as the bridge sent it. Each draft sends it back,
	// because the bridge keeps no state between calls. A preview has no
	// message, thus it cannot have a draft.
	message json.RawMessage
}

type viewMessage struct {
	Authority string          `json:"authority"`
	Coverage  json.RawMessage `json:"coverage"`
	Proved    []string        `json:"proved"`
	Objects   []*record       `json:"objects"`
}

// LoadOptions sets how much to load.
type LoadOptions struct {
	// Follow lists the links to follow, such as "default-pool.members.node".
	// The load reads all objects of each kind that it follows.
	Follow []string
	// Whole says that the source covers all partitions of the full
	// configuration. The source is the access of the account, or a text file.
	// Only then can an object be ErrNotFound, or can a draft delete it safely.
	//
	// A UCS archive always covers everything. A live device never proves that
	// an object is unused, because the load does not read all kinds.
	Whole bool
}

// Load reads all objects of a kind, and the kinds that the options follow, into
// one view. The adaptor must use an archive or the native REST driver.
func (adaptor Adaptor) Load(ctx context.Context, kind string, options LoadOptions) (*View, error) {
	input := struct {
		Driver    ReadDriver `json:"driver"`
		Authority string     `json:"authority"`
		Kind      string     `json:"kind"`
		Follow    []string   `json:"follow,omitempty"`
		Whole     bool       `json:"whole"`
	}{adaptor.settings(), adaptor.authority, kind, options.Follow, options.Whole}
	var raw json.RawMessage
	if err := adaptor.invoke(ctx, "object_view", input, &raw); err != nil {
		return nil, err
	}
	var message viewMessage
	if err := json.Unmarshal(raw, &message); err != nil {
		return nil, err
	}
	view := &View{
		client: adaptor.client, authority: message.Authority,
		whole:  len(message.Coverage) == 0 || string(message.Coverage) == "null",
		proved: map[string]bool{}, objects: message.Objects, message: raw,
	}
	for _, kind := range message.Proved {
		view.proved[kind] = true
	}
	return view, view.connect()
}

// connect makes the reverse links once, so that readers of the view do not take
// a lock.
func (view *View) connect() error {
	view.index = make(map[ObjectRef]int, len(view.objects))
	view.refs = make([]ObjectRef, len(view.objects))
	view.parts = map[int][]int{}
	view.users = map[int][]Use{}
	for at, each := range view.objects {
		if each == nil {
			continue
		}
		ref := ObjectRef{Kind: each.Kind, Name: each.Name}
		if each.Parent != nil {
			if *each.Parent < 0 || *each.Parent >= len(view.objects) || view.refs[*each.Parent].Kind == "" {
				return fmt.Errorf("object %d has no owner", at)
			}
			ref.Parent = view.refs[*each.Parent].key()
			view.parts[*each.Parent] = append(view.parts[*each.Parent], at)
		}
		view.refs[at] = ref
		view.index[ref] = at
	}
	for at, each := range view.objects {
		if each == nil {
			continue
		}
		for _, link := range each.Links {
			if link.To == nil {
				continue
			}
			if *link.To < 0 || *link.To >= len(view.objects) || view.objects[*link.To] == nil {
				return fmt.Errorf("object %d links to one that is not there", at)
			}
			use := Use{Object: view.open(at), Field: link.Field, InText: link.InText}
			view.users[*link.To] = append(view.users[*link.To], use)
		}
	}
	return nil
}

func (view *View) record(at int) *record { return view.objects[at] }
func (view *View) ref(at int) ObjectRef  { return view.refs[at] }
func (view *View) usedBy(at int) []Use   { return append([]Use(nil), view.users[at]...) }

func (view *View) open(at int) Object {
	position := object{view, at}
	if make, ok := kinds[view.objects[at].Kind]; ok {
		return make(position)
	}
	return GenericObject{position}
}

// Authority is the name of the device or archive.
func (view *View) Authority() string { return view.authority }

// Whole reports if the view covers the full configuration.
func (view *View) Whole() bool { return view.whole }

// Objects lists all objects, with parts such as pool members.
func (view *View) Objects() []Object {
	found := make([]Object, 0, len(view.objects))
	for at, each := range view.objects {
		if each != nil {
			found = append(found, view.open(at))
		}
	}
	return found
}

// Get finds an object by its identity, for example one from an older view.
func (view *View) Get(ref ObjectRef) (Object, error) {
	if at, ok := view.index[ref]; ok {
		return view.open(at), nil
	}
	reason := ErrNotLoaded
	if view.proved[ref.Kind] {
		reason = ErrNotFound
	}
	return nil, &LinkError{Field: ref.Kind, Target: ref.Name, Reason: reason}
}

func find[T Object](view *View, ref ObjectRef) (T, error) {
	found, err := view.Get(ref)
	if err != nil {
		var none T
		return none, err
	}
	return typed[T](found, ref.Kind)
}

func list[T Object](view *View, kind string) []T {
	var found []T
	for at, each := range view.objects {
		if each != nil && each.Kind == kind {
			if next, ok := view.open(at).(T); ok {
				found = append(found, next)
			}
		}
	}
	return found
}
