// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package document

import (
	"encoding/json"
	"fmt"
	"iter"
	"reflect"
	"slices"
	"strings"
	"sync"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

// Object is a block of a document, of any class. Use a type switch or [As] to
// get the type of the class. Only the types of the packages of the engines
// implement it, and [Unknown].
type Object interface {
	// Node returns the place of the block in its document.
	Node() Node
	fmt.Stringer

	self() Base
}

// Base is in each type of a class. A program does not use it.
type Base struct{ node Node }

func (base Base) self() Base { return base }

// Node returns the place of the block in its document.
func (base Base) Node() Node { return base.node }

// String returns the path of the block. It has * in the place of a name that is
// a secret.
func (base Base) String() string {
	if base.node.block == nil || base.node.block.shown() == "" {
		return "the document"
	}
	return base.node.block.shown()
}

// GoString keeps the values of the document out of %#v.
func (base Base) GoString() string { return "document.Object(" + base.String() + ")" }

// Unknown is a block whose class the types do not have. The JSON of its node
// has its properties.
type Unknown struct{ Base }

// Node is the place of a block in its document. The methods are not in the
// block itself, so that a block can have a property of any name.
type Node struct {
	source *source
	block  *block
}

// Path returns the JSON pointer of the block, such as /web/app/pool.
func (node Node) Path() string {
	if node.block == nil {
		return ""
	}
	return node.block.Path
}

// Name returns the name that the document gives to the block, such as pool.
func (node Node) Name() string {
	path := node.Path()
	step := path[strings.LastIndexByte(path, '/')+1:]
	return strings.NewReplacer("~1", "/", "~0", "~").Replace(step)
}

// Class returns the class of the engine, such as Monitor:http for a variant. It
// is empty if the types do not have it.
func (node Node) Class() string {
	if node.block == nil {
		return ""
	}
	return node.block.Class
}

// Parent returns the block that has this one. It is false for the whole document.
func (node Node) Parent() (Object, bool) {
	if node.block == nil || node.block.Parent == nil {
		return nil, false
	}
	return node.source.object(*node.block.Parent)
}

// UsedBy returns each link of the document that leads to the block.
func (node Node) UsedBy() []User {
	if node.block == nil {
		return nil
	}
	users := make([]User, 0, len(node.block.Users))
	for _, user := range node.block.Users {
		if object, ok := node.source.object(user.Object); ok {
			users = append(users, User{object, user.Path})
		}
	}
	return users
}

// Has tells if the document gives a property, by its name in the document. If
// not, a read returns the default or [objects.ErrNotSet].
func (node Node) Has(property string) bool {
	return node.block != nil && slices.Contains(node.block.Given, property)
}

// UnknownProperties returns the names in the document that the class does not
// have.
func (node Node) UnknownProperties() []string {
	if node.block == nil {
		return nil
	}
	return slices.Clone(node.block.Unknown)
}

// JSON returns the JSON of the block, with its secrets.
func (node Node) JSON() (json.RawMessage, error) {
	if node.block == nil {
		return nil, noObject()
	}
	return at(node.source.text, node.block.Path)
}

// at returns the JSON at a JSON pointer.
func at(text json.RawMessage, pointer string) (json.RawMessage, error) {
	if pointer == "" {
		return slices.Clone(text), nil
	}
	for step := range strings.SplitSeq(pointer[1:], "/") {
		name := strings.NewReplacer("~1", "/", "~0", "~").Replace(step)
		var err error
		if text[0] == '[' {
			var items []json.RawMessage
			var index int
			if err = json.Unmarshal(text, &items); err == nil {
				if _, err = fmt.Sscan(name, &index); err == nil {
					text = items[index]
				}
			}
		} else {
			var items map[string]json.RawMessage
			err = json.Unmarshal(text, &items)
			text = items[name]
		}
		if err != nil {
			return nil, err
		}
	}
	return slices.Clone(text), nil
}

// User is a link that leads to a block.
type User struct {
	// Object is the nearest block that has the link.
	Object Object
	// Path is the JSON pointer of the link, such as /web/app/service/pool.
	Path string
}

func noObject() error {
	return invalid("bigip.go.object", "the zero value of the type is not a block: get one from a document")
}

// As returns a block as one class. It is false if the block has another class.
// A type with variants, such as as3.Monitor, fits each variant.
func As[T Object](object Object) (T, bool) {
	var zero T
	if object == nil {
		return zero, false
	}
	if found, ok := object.(T); ok {
		return found, true
	}
	made := reflect.New(reflect.TypeFor[T]()).Elem()
	if !setObject(made, object.self()) {
		return zero, false
	}
	return made.Interface().(T), true
}

// classes are the classes by the type of each, from the packages of the engines.
var classes sync.Map

func className[T Object]() string {
	if id, ok := classes.Load(reflect.TypeFor[T]()); ok {
		return id.(string)
	}
	return "block"
}

// setObject puts a block into a value of the type of its class.
func setObject(out reflect.Value, base Base) bool {
	own := out.Type()
	if own.Kind() == reflect.Interface {
		object, ok := base.node.source.object(base.node.block.Path)
		if !ok || !reflect.TypeOf(object).Implements(own) {
			return false
		}
		out.Set(reflect.ValueOf(object))
		return true
	}
	found, ok := classes.Load(own)
	if !ok {
		return false
	}
	id, class := found.(string), base.node.block.Class
	if class != id && !strings.HasPrefix(class, id+":") {
		return false
	}
	for out.Type() != reflect.TypeFor[Base]() {
		// The type of a variant has the type of the class, which has the base.
		out = out.Field(0)
	}
	out.Set(reflect.ValueOf(base))
	return true
}

// Engine has the types of the documents of an engine. The package of the engine
// has one, and a program uses the Parse function of that package.
type Engine struct {
	name  string
	types map[string]reflect.Type
}

// NewEngine is for the package of an engine. It takes the zero value of the type
// of each class by the ID of the class.
func NewEngine(name string, zeros map[string]Object) *Engine {
	engine := &Engine{name, make(map[string]reflect.Type, len(zeros))}
	for id, zero := range zeros {
		own := reflect.TypeOf(zero)
		engine.types[id] = own
		classes.Store(own, id)
	}
	return engine
}

// Finding is something that does not follow the types. It never has a value of
// the document.
type Finding struct {
	// Path is the JSON pointer of the value. It has * in the place of a name
	// that is a secret.
	Path string `json:"path"`
	// Level is error for a wrong type. It is warning for something that can be
	// correct for another version of the engine.
	Level string `json:"level"`
	// Rule is for example type, unknown_property, missing or limit.
	Rule string `json:"rule"`
	// Text is the finding as a sentence.
	Text string `json:"text"`
	// Expected are the types that the value can have, for the rule type.
	Expected []string `json:"expected"`
	// Property is the property, for the rules missing and unknown_class.
	Property string `json:"property"`
}

// String returns the text.
func (finding Finding) String() string { return finding.Text }

// Document is a document of an engine, with its objects, its links and its
// check. It cannot change, and goroutines can share it.
type Document struct{ source *source }

type block struct {
	Path    string   `json:"path"`
	Shown   *string  `json:"shown"`
	Native  *string  `json:"native"`
	Class   string   `json:"class"`
	Parent  *string  `json:"parent"`
	Values  entries  `json:"values"`
	Given   []string `json:"given"`
	Others  entries  `json:"others"`
	Unknown []string `json:"unknown"`
	Users   []struct {
		Object string `json:"object"`
		Path   string `json:"path"`
	} `json:"used_by"`
}

func (block *block) shown() string {
	if block.Shown != nil {
		return *block.Shown
	}
	return block.Path
}

// source is the document with the answer of the library.
type source struct {
	engine *Engine
	text   json.RawMessage
	whole  bool
	reply  struct {
		Version  string    `json:"version"`
		Root     data      `json:"root"`
		Objects  []*block  `json:"objects"`
		Findings []Finding `json:"findings"`
	}
	blocks map[string]*block
	view   func() (*native.View, error)
}

// Parse is for the package of an engine. It reads a document, or one object of
// a class.
func (engine *Engine) Parse(text []byte, class Object) (*Document, error) {
	id := ""
	if class != nil {
		found, _ := classes.Load(reflect.TypeOf(class))
		id, _ = found.(string)
		if engine.types[id] != reflect.TypeOf(class) {
			return nil, invalid("bigip.call.argument", fmt.Sprintf("%T is no class of %s", class, engine.name))
		}
		id, _, _ = strings.Cut(id, ":")
	}
	// The error of the parser can have a part of the document.
	if !json.Valid(text) {
		return nil, invalid("bigip.call.argument", "the document is not JSON")
	}
	source := &source{engine: engine, text: slices.Clone(text), whole: class == nil}
	reply, err := native.ReadDocument(engine.name, id, source.text)
	if err != nil {
		return nil, err
	}
	if err := json.Unmarshal(reply, &source.reply); err != nil {
		return nil, &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the reply of the library: " + err.Error()}
	}
	source.blocks = make(map[string]*block, len(source.reply.Objects))
	for _, block := range source.reply.Objects {
		source.blocks[block.Path] = block
	}
	source.view = sync.OnceValues(func() (*native.View, error) {
		if !source.whole {
			return nil, invalid("bigip.call.argument", "a block has native objects only in its whole document")
		}
		return native.DocumentView(engine.name, source.text)
	})
	return &Document{source}, nil
}

func (source *source) object(path string) (Object, bool) {
	block, ok := source.blocks[path]
	if !ok {
		return nil, false
	}
	base := Base{Node{source, block}}
	if own, ok := source.engine.types[block.Class]; ok {
		made := reflect.New(own).Elem()
		if setObject(made, base) {
			return made.Interface().(Object), true
		}
	}
	return Unknown{base}, true
}

// Engine returns the engine, such as as3.
func (document *Document) Engine() string { return document.source.engine.name }

// Version returns the version of the engine that the types are from.
func (document *Document) Version() string { return document.source.reply.Version }

// Findings returns what does not follow the types.
func (document *Document) Findings() []Finding { return slices.Clone(document.source.reply.Findings) }

// Value returns the whole document: a block, or a list of them.
func (document *Document) Value() Value { return Value{document.source, &document.source.reply.Root} }

// JSON returns the document as the program gave it, with its secrets.
func (document *Document) JSON() json.RawMessage { return slices.Clone(document.source.text) }

// At returns the block at a JSON pointer, such as /web/app/pool.
func (document *Document) At(pointer string) (Object, bool) { return document.source.object(pointer) }

// String returns the engine and the number of blocks.
func (document *Document) String() string {
	return fmt.Sprintf("%s %s: %d blocks", document.Engine(), document.Version(), len(document.source.blocks))
}

// GoString keeps the values of the document out of %#v.
func (document *Document) GoString() string { return "document.Document(" + document.String() + ")" }

// Root returns the block of the whole document:
//
//	device, err := document.Root[onboarding.Device](declaration)
func Root[T Object](document *Document) (T, error) {
	if object, ok := document.Value().Object(); ok {
		if found, ok := As[T](object); ok {
			return found, nil
		}
	}
	var zero T
	return zero, invalid("bigip.document.type", "the document is no "+className[T]())
}

// Get returns the block at a JSON pointer as one class.
func Get[T Object](document *Document, pointer string) (T, error) {
	var zero T
	object, ok := document.At(pointer)
	if !ok {
		return zero, &bigip.Error{Code: "bigip.document.no-object", Class: bigip.ClassNotFound, Message: "the document has no block at that path"}
	}
	if found, ok := As[T](object); ok {
		return found, nil
	}
	return zero, invalid("bigip.document.type", object.String()+" is no "+className[T]())
}

// All ranges over the blocks of one class, at any depth, with the path of each:
//
//	for path, pool := range document.All[as3.Pool](declaration) {
func All[T Object](document *Document) iter.Seq2[string, T] {
	return func(yield func(string, T) bool) {
		for _, block := range document.source.reply.Objects {
			object, _ := document.source.object(block.Path)
			if found, ok := As[T](object); ok && !yield(block.Path, found) {
				return
			}
		}
	}
}

// Objects are the objects of a block by the names that the document gives, in
// the order of the document.
type Objects struct {
	names   []string
	objects []Object
}

// Len returns the number of objects.
func (list Objects) Len() int { return len(list.names) }

// Get returns the object of a name.
func (list Objects) Get(name string) (Object, bool) {
	index := slices.Index(list.names, name)
	if index < 0 {
		return nil, false
	}
	return list.objects[index], true
}

// All ranges over the names and the objects.
func (list Objects) All() iter.Seq2[string, Object] { return Of[Object](list) }

// Of ranges over the objects of one class:
//
//	for name, application := range document.Of[as3.Application](list) {
func Of[T Object](list Objects) iter.Seq2[string, T] {
	return func(yield func(string, T) bool) {
		for index, object := range list.objects {
			if found, ok := As[T](object); ok && !yield(list.names[index], found) {
				return
			}
		}
	}
}

// Read returns a property of a block in a Go type, by its name in the document.
// The methods of the generated types use it. A program can use it for a
// property that only some variants of a class have.
//
// T is string or a type of it, bool, int64, float64, [time.Time],
// [model.Network], [Value], [Link], the type of a class, or a slice or a map
// from string of one of them.
func Read[T any](object Object, property string) (T, error) {
	var out T
	base := object.self()
	if base.node.block == nil {
		return out, noObject()
	}
	values := base.node.block.Values
	index := slices.Index(values.names, property)
	if index < 0 || values.items[index].kind == Null && values.items[index].err == nil {
		return out, fmt.Errorf("%s %s: %w", base, property, objects.ErrNotSet)
	}
	value := Value{base.node.source, &values.items[index]}
	if link, ok := any(&out).(interface{ set(Value) }); ok {
		link.set(value)
		return out, nil
	}
	if err := value.failure(); err != nil {
		return out, err
	}
	if !decode(value, reflect.ValueOf(&out).Elem()) {
		var zero T
		return zero, invalid("bigip.document.type", fmt.Sprintf("%s %s: the value has another type", base, property))
	}
	return out, nil
}

// ReadLink returns a link of a block, by its name in the document. The link has
// the error of the property.
func ReadLink[T Object](object Object, property string) Link[T] {
	link, err := Read[Link[T]](object, property)
	link.err = err
	return link
}

// ReadObjects returns the objects of a block by the names that the document
// gives. The methods of the generated types use it.
func ReadObjects(object Object) (Objects, error) {
	var list Objects
	base := object.self()
	if base.node.block == nil {
		return list, noObject()
	}
	others := base.node.block.Others
	for index := range others.items {
		value := Value{base.node.source, &others.items[index]}
		if err := value.failure(); err != nil {
			return Objects{}, err
		}
		if found, ok := value.Object(); ok {
			list.names = append(list.names, others.names[index])
			list.objects = append(list.objects, found)
		}
	}
	return list, nil
}

// ReadEntries returns the values with a name that the document gives. The
// methods of the generated types use it.
func ReadEntries[T any](object Object) (map[string]T, error) {
	base := object.self()
	if base.node.block == nil {
		return nil, noObject()
	}
	others := base.node.block.Others
	value := Value{base.node.source, &data{kind: Map, names: others.names, items: others.items}}
	if err := value.failure(); err != nil {
		return nil, err
	}
	var out map[string]T
	if !decode(value, reflect.ValueOf(&out).Elem()) {
		return nil, invalid("bigip.document.type", base.String()+": a value has another type")
	}
	return out, nil
}

func decode(value Value, out reflect.Value) bool {
	if link, ok := out.Addr().Interface().(interface{ set(Value) }); ok {
		link.set(value)
		return true
	}
	switch into := out.Addr().Interface().(type) {
	case *Value:
		*into = value
		return true
	case *time.Time:
		found, ok := value.Time()
		*into = found
		return ok
	case *model.Network:
		found, ok := value.Network()
		*into = found
		return ok
	}
	switch out.Kind() {
	case reflect.String:
		out.SetString(value.Text())
		return value.Type() == Text
	case reflect.Bool:
		found, ok := value.Flag()
		out.SetBool(found)
		return ok
	case reflect.Int64:
		found, ok := value.Integer()
		out.SetInt(found)
		return ok
	case reflect.Float64:
		found, ok := value.Number()
		out.SetFloat(found)
		return ok
	case reflect.Slice:
		items, ok := value.List()
		if !ok {
			return false
		}
		out.Set(reflect.MakeSlice(out.Type(), len(items), len(items)))
		for index, item := range items {
			if !decode(item, out.Index(index)) {
				return false
			}
		}
		return true
	case reflect.Map:
		items, ok := value.Map()
		if !ok {
			return false
		}
		out.Set(reflect.MakeMapWithSize(out.Type(), len(items)))
		for name, item := range items {
			one := reflect.New(out.Type().Elem()).Elem()
			if !decode(item, one) {
				return false
			}
			out.SetMapIndex(reflect.ValueOf(name), one)
		}
		return true
	}
	object, ok := value.Object()
	return ok && setObject(out, object.self())
}

// View returns the native objects that a document sets. The root of a document
// of DO, and of the Declarative API, has it as a method.
func View(object Object) (*native.View, error) {
	base := object.self()
	if base.node.block == nil {
		return nil, noObject()
	}
	return base.node.source.view()
}

func nativeAt(object Object, view *native.View, index int) (objects.Object, error) {
	block := object.self().node.block
	path := block.Path
	if block.Native != nil {
		path = *block.Native
	}
	found, err := view.DocumentObject(path, index)
	if err != nil || found == nil {
		return nil, err
	}
	return objects.Find(view, found.Key())
}

// Native returns the main native object that a block sets. The methods of the
// generated types use it.
func Native[T objects.Object](object Object) (T, error) {
	var zero T
	view, err := View(object)
	if err != nil {
		return zero, err
	}
	found, err := nativeAt(object, view, 0)
	if err != nil {
		return zero, err
	}
	if native, ok := found.(T); ok {
		return native, nil
	}
	return zero, invalid("bigip.document.type", object.String()+" sets no such native object")
}

// Natives returns each native object that a block sets, the main one first. The
// methods of the generated types use it.
func Natives(object Object) ([]objects.Object, error) {
	view, err := View(object)
	if err != nil {
		return nil, err
	}
	var all []objects.Object
	for {
		found, err := nativeAt(object, view, len(all))
		if err != nil {
			return nil, err
		}
		if found == nil {
			return all, nil
		}
		all = append(all, found)
	}
}
