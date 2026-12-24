// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package objects

import (
	"errors"
	"fmt"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

// ErrNotSet matches the error of a field, or of a link, that is not set on the
// device.
var ErrNotSet = errors.New("not set")

type notSetError struct {
	key   native.Key
	field string
}

func (err *notSetError) Error() string { return err.key.String() + " " + err.field + ": not set" }
func (err *notSetError) Unwrap() error { return ErrNotSet }

func invalid(code, message string) error {
	return &bigip.Error{Code: code, Class: bigip.ClassInvalid, Message: message}
}

// Object is an object of any kind. Use a type switch to get the type of the
// kind:
//
//	switch profile := object.(type) {
//	case objects.LTMProfileClientSSL:
//	case objects.LTMProfileHTTP:
//	}
//
// Only the types of this package implement it.
type Object interface {
	// Kind returns the catalogue kind, such as ltm/pool.
	Kind() string
	// Name returns the full path, such as /Shop/checkout. It is empty for the
	// only object of its kind.
	Name() string
	// NativeKey returns the kind and the name, for the package native.
	NativeKey() native.Key
	// Observation returns the facts that the load read.
	Observation() *native.Observation
	// Parent returns the object that has this one as a part. It is false for
	// an object that is not a part.
	Parent() (Object, bool)
	// UsedBy returns each object of the view that has a link to this one.
	UsedBy() (Users, error)
	fmt.Stringer

	self() node
}

// node is one object of a view.
type node struct {
	view  *native.View
	facts *native.Observation
}

func (object node) self() node { return object }

// Name returns the full path, such as /Shop/checkout. It is empty for the only
// object of its kind.
func (object node) Name() string { return object.NativeKey().Name }

// NativeKey returns the kind and the name, for the package native.
func (object node) NativeKey() native.Key {
	if object.facts == nil {
		return native.Key{}
	}
	return object.facts.Key()
}

// Observation returns the facts that the load read.
func (object node) Observation() *native.Observation { return object.facts }

// String returns the kind and the name.
func (object node) String() string { return object.NativeKey().String() }

// Parent returns the object that has this one as a part. It is false for an
// object that is not a part.
func (object node) Parent() (Object, bool) {
	key, ok := object.NativeKey().Parent()
	if !ok {
		return nil, false
	}
	parent, ok := object.view.Get(key)
	if !ok {
		return nil, false
	}
	return typed(node{object.view, parent}), true
}

// UsedBy returns each object of the view that has a link to this one.
func (object node) UsedBy() (Users, error) {
	if object.view == nil {
		return Users{}, noObject()
	}
	links, complete, err := object.view.Users(object.facts)
	if err != nil {
		return Users{}, err
	}
	users := Users{Complete: complete}
	for _, link := range links {
		if link.Object != nil {
			users.Users = append(users.Users, User{typed(node{object.view, link.Object}), link.Field})
		}
	}
	return users, nil
}

func noObject() error {
	return invalid("bigip.go.object", "the zero value of the type is not an object: get one from a view")
}

// Users are the objects that use an object.
type Users struct {
	Users []User
	// Complete is true if the load read every kind that can use the object.
	// If it is false, an empty list does not prove that nothing uses it.
	Complete bool
}

// User is an object with a link to another one.
type User struct {
	// Object has the link. The user of a certificate is an entry of a
	// profile, and [User.Owner] returns that profile.
	Object Object
	// Field is the catalogue name of the field of the link.
	Field string
}

// Owner returns the object that has the user as a part, or the user itself.
func (user User) Owner() Object {
	owner := user.Object
	for {
		parent, ok := owner.Parent()
		if !ok {
			return owner
		}
		owner = parent
	}
}

// Type is the constraint of the types of this package that are for one kind,
// such as [LTMPool].
type Type interface {
	~struct{ node }
	Object
}

// Other is an object of a kind that this version of the package has no type for.
type Other struct{ node }

// Kind returns the catalogue kind.
func (object Other) Kind() string { return object.NativeKey().Kind }

func wrap[T Type](object node) Object { return T(struct{ node }{object}) }

// typed returns the object with the type of its kind.
func typed(object node) Object {
	if make, ok := types[object.NativeKey().Kind]; ok {
		return make(object)
	}
	return Other{object}
}

func kindOf[T Type]() string {
	var zero T
	return zero.Kind()
}

// Get returns the object of a name, such as /Shop/checkout. The name of the only
// object of its kind is empty.
//
// The error matches [bigip.ErrNotFound] if the device does not have the object.
// It is another error if the load did not read it, or if the device refused the
// kind.
func Get[T Type](view *native.View, name string) (T, error) {
	key := native.Key{Kind: kindOf[T](), Name: name}
	found, ok := view.Get(key)
	if ok && found.Presence() != native.Absent {
		return T(struct{ node }{node{view, found}}), nil
	}
	var zero T
	return zero, missing(view, key)
}

// Find returns the object of a key of any kind, with the errors of [Get].
func Find(view *native.View, key native.Key) (Object, error) {
	found, ok := view.Get(key)
	if ok && found.Presence() != native.Absent {
		return typed(node{view, found}), nil
	}
	return nil, missing(view, key)
}

func missing(view *native.View, key native.Key) error {
	if err := view.ObjectError(key); err != nil {
		return err
	}
	return &bigip.Error{
		Code: "bigip.view.not-found", Class: bigip.ClassNotFound,
		Message: view.Authority() + " has no " + key.String(), Target: key.String(), Device: view.Authority(),
	}
}

// All returns every object of a kind. The error tells if the load did not read
// the kind, or if the device refused it. No object and no error is a device that
// has none.
func All[T Type](view *native.View) ([]T, error) {
	kind := kindOf[T]()
	if err := view.KindError(kind); err != nil {
		return nil, err
	}
	var found []T
	for _, facts := range view.Observations() {
		if facts.Key().Kind == kind && facts.Presence() != native.Absent {
			found = append(found, T(struct{ node }{node{view, facts}}))
		}
	}
	return found, nil
}

// Ref is the name of an object of one kind. It needs no view, so it can name an
// object that a program did not read, or that does not exist yet.
type Ref[T Object] struct{ key native.Key }

// At returns the name of an object of a kind:
//
//	objects.At[objects.LTMPool]("/Shop/web")
func At[T Type](name string) Ref[T] { return Ref[T]{native.Key{Kind: kindOf[T](), Name: name}} }

// Ref returns the name itself, so that a name fits where an object fits.
func (ref Ref[T]) Ref() Ref[T] { return ref }

// Name returns the full path.
func (ref Ref[T]) Name() string { return ref.key.Name }

// NativeKey returns the kind and the name, for the package native.
func (ref Ref[T]) NativeKey() native.Key { return ref.key }

// String returns the kind and the name.
func (ref Ref[T]) String() string { return ref.key.String() }

// Named is an object of a kind, or the name of one: an [LTMPool] and a
// [Ref] of it are both a Named[LTMPool].
type Named[T Object] interface{ Ref() Ref[T] }

// Target is an object of any kind, or the name of one.
type Target interface{ NativeKey() native.Key }
