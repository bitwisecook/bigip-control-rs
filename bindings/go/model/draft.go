// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
	"strings"
)

// Draft holds changes to one view. The view itself does not change. Each call
// records one change. A draft keeps the first mistake, and Check and Plan
// return it. Only one goroutine can use a draft.
type Draft struct {
	view  *View
	edits []map[string]any
	added []*record
	err   error
}

// Draft starts a set of changes to the view.
func (view *View) Draft() *Draft { return &Draft{view: view} }

// User is one use of an object, as plain values that do not depend on a view.
type User struct {
	Object ObjectRef
	Field  string
}

// RefusalReason is the type of problem that a Refusal reports.
type RefusalReason string

const (
	// RefusedInUse means that another object has a link to a deleted object.
	RefusedInUse RefusalReason = "in_use"
	// RefusedMayBeInUse means that the name of a deleted object is in code, or
	// in a field that the catalogue does not describe. After a person examines
	// it, call Draft.Reviewed.
	RefusedMayBeInUse RefusalReason = "may_be_in_use"
	// RefusedNotProved means that the view does not contain all the objects
	// that can use the deleted one.
	RefusedNotProved RefusalReason = "not_proved"
	// RefusedNameTaken means that two objects have the same name.
	RefusedNameTaken RefusalReason = "name_taken"
	// RefusedValueTaken means that two objects have the same value in a field
	// that must be unique.
	RefusedValueTaken RefusalReason = "value_taken"
	// RefusedNotVisible means that an object uses one in a partition that it
	// cannot see.
	RefusedNotVisible RefusalReason = "not_visible"
)

// Refusal is one reason why the result of a draft is not valid.
type Refusal struct {
	Reason RefusalReason
	Object ObjectRef
	// Users are the objects that use this one, if that is the reason.
	Users []User
	// Other is the second object of a conflict.
	Other   *ObjectRef
	Message string
}

// RefusedError holds all the reasons why the result of a draft is not valid.
type RefusedError struct{ Refusals []Refusal }

func (err *RefusedError) Error() string {
	messages := make([]string, len(err.Refusals))
	for i, refusal := range err.Refusals {
		messages[i] = refusal.Message
	}
	return strings.Join(messages, "; ")
}

// BlockedError means that there is no safe order of steps.
type BlockedError struct {
	// Reason is one of these:
	//
	// - still_named: text still contains the old name of an object.
	// - not_proved: the plan must delete an object, but the view does not
	//   contain all its possible users.
	// - cannot_coexist: the plan cannot make a copy of the object, thus
	//   PlanOptions.Move must contain its kind.
	// - needs_temporary_name: the new names form a loop. Set
	//   PlanOptions.Temporary.
	// - values_in_loop: each object waits for a value that another one has.
	// - only_at_creation: a field can be set only when the object is created.
	Reason string
	// Objects are the objects that block the plan. For still_named, change the
	// text of each object, then call Draft.Reviewed for it.
	Objects []ObjectRef
	Message string
}

func (err *BlockedError) Error() string { return err.Message }

// ChangeAction is the type of a ChangeStep.
type ChangeAction string

const (
	// ChangeCreate creates an object. If CopyOf is set, the new object is a
	// copy.
	ChangeCreate ChangeAction = "create"
	// ChangeMove renames an object in place. To is its new identity.
	ChangeMove ChangeAction = "move"
	// ChangeFields sets or clears fields.
	ChangeFields ChangeAction = "change"
	// ChangeDelete deletes an object and its parts.
	ChangeDelete ChangeAction = "delete"
)

// Setting is the new value of a field. If Value and Links are empty, the step
// clears the field.
type Setting struct {
	// Value is a string, int64, bool, Address, Destination or nil.
	Value any
	Links []ObjectRef
}

// ChangeStep is one change to one object.
type ChangeStep struct {
	Action   ChangeAction
	Object   ObjectRef
	CopyOf   *ObjectRef
	To       *ObjectRef
	Settings map[string]Setting
}

// Review is code that contains a name that the plan changes. The library does
// not rewrite code, thus a person must examine it.
type Review struct{ User, Old, New ObjectRef }

// ChangePlan holds steps in a safe order. A person must examine the code in
// Review before the steps run.
type ChangePlan struct {
	Review []Review
	Steps  []ChangeStep
}

// PlanOptions sets the limits for a plan.
type PlanOptions struct {
	// Move lists the kinds that the plan can rename in place. For other kinds,
	// the plan copies the object, moves its users to the copy and deletes the
	// original.
	Move []string
	// Temporary is a text that the plan adds to a name when two objects
	// exchange names.
	Temporary string
}

// Rename changes the name of an object, and all links to it.
func (draft *Draft) Rename(target Object, name string) {
	draft.change("rename", target, map[string]any{"name": name})
}

// MoveFolder moves all the objects of a folder to another folder.
func (draft *Draft) MoveFolder(from, to Folder) {
	draft.edit(map[string]any{"edit": "move_folder", "from": from, "to": to})
}

// Delete deletes an object and its parts.
func (draft *Draft) Delete(target Object) { draft.change("delete", target, nil) }

// Reviewed records that a person examined the names in the code of an object.
func (draft *Draft) Reviewed(target Object) { draft.change("reviewed", target, nil) }

// Check returns the first mistake in the edits, or a RefusedError with all the
// reasons why the result is not valid.
func (draft *Draft) Check(ctx context.Context) error {
	_, err := draft.run(ctx, nil)
	return err
}

// Preview returns a view of the result of the draft, valid or not. You cannot
// make a draft of this view, or use its objects in another one.
func (draft *Draft) Preview(ctx context.Context) (*View, error) {
	state, err := draft.run(ctx, nil)
	if refused := (*RefusedError)(nil); err != nil && !errors.As(err, &refused) {
		return nil, err
	}
	view := *draft.view
	view.message = nil
	view.objects = append(append([]*record(nil), draft.view.objects...), draft.added...)
	for text, changed := range state.Changed {
		at, err := strconv.Atoi(text)
		if err != nil || at < 0 || at >= len(view.objects) {
			return nil, fmt.Errorf("the draft has no object %s", text)
		}
		// No other object can have a link to an object that only this draft
		// contains.
		changed.UsersKnown = at >= len(draft.view.objects) || draft.view.objects[at].UsersKnown
		view.objects[at] = changed
	}
	for _, at := range state.Removed {
		if at < 0 || at >= len(view.objects) {
			return nil, fmt.Errorf("the draft has no object %d", at)
		}
		view.objects[at] = nil
	}
	return &view, view.connect()
}

// Plan puts the changes in a safe order. It returns the same errors as Check,
// and a BlockedError if there is no safe order.
//
// Deprecated: use [Draft.Preview] for the result offline, or the Preview of a
// Transaction of the package adaptor/native for a change to a device. Plan
// stays for one minor version.
func (draft *Draft) Plan(ctx context.Context, options PlanOptions) (*ChangePlan, error) {
	allowed := map[string]any{"move": append([]string{}, options.Move...)}
	if options.Temporary != "" {
		allowed["temporary"] = options.Temporary
	}
	state, err := draft.run(ctx, allowed)
	if err != nil {
		return nil, err
	}
	if blocked := state.Plan.Blocked; blocked != nil {
		return nil, &BlockedError{blocked.Reason, refs(blocked.Objects), blocked.Message}
	}
	plan := &ChangePlan{}
	for _, review := range state.Plan.Review {
		plan.Review = append(plan.Review, Review{review.User.ref(), review.Old.ref(), review.New.ref()})
	}
	for _, step := range state.Plan.Steps {
		settings, err := step.settings()
		if err != nil {
			return nil, err
		}
		plan.Steps = append(plan.Steps, ChangeStep{
			Action: step.Action, Object: step.Object.ref(), CopyOf: step.CopyOf.optional(),
			To: step.To.optional(), Settings: settings,
		})
	}
	return plan, nil
}

type refMessage struct {
	Kind   string      `json:"kind"`
	Name   string      `json:"name"`
	Parent *refMessage `json:"parent"`
}

func (message *refMessage) ref() ObjectRef {
	ref := ObjectRef{Kind: message.Kind, Name: message.Name}
	if message.Parent != nil {
		ref.Parent = message.Parent.ref().key()
	}
	return ref
}

func (message *refMessage) optional() *ObjectRef {
	if message == nil {
		return nil
	}
	ref := message.ref()
	return &ref
}

func refs(messages []refMessage) []ObjectRef {
	var found []ObjectRef
	for _, message := range messages {
		found = append(found, message.ref())
	}
	return found
}

type stepMessage struct {
	Action   ChangeAction `json:"action"`
	Object   refMessage   `json:"object"`
	CopyOf   *refMessage  `json:"copy_of"`
	To       *refMessage  `json:"to"`
	Settings map[string]struct {
		Value json.RawMessage `json:"value"`
		Links []refMessage    `json:"links"`
	} `json:"settings"`
}

func (message stepMessage) settings() (map[string]Setting, error) {
	if len(message.Settings) == 0 {
		return nil, nil
	}
	settings := make(map[string]Setting, len(message.Settings))
	for field, stored := range message.Settings {
		value, err := readValue(stored.Value)
		if err != nil {
			return nil, err
		}
		settings[field] = Setting{Value: value, Links: refs(stored.Links)}
	}
	return settings, nil
}

func readValue(stored json.RawMessage) (any, error) {
	if len(stored) == 0 {
		return nil, nil
	}
	switch stored[0] {
	case '"':
		var text string
		return text, json.Unmarshal(stored, &text)
	case 't', 'f':
		return stored[0] == 't', nil
	case '{':
		if destination, err := readDestination(stored); err == nil {
			return destination, nil
		}
		return readAddress(stored)
	default:
		return strconv.ParseInt(string(stored), 10, 64)
	}
}

type draftState struct {
	Changed  map[string]*record `json:"changed"`
	Removed  []int              `json:"removed"`
	Refusals []struct {
		Reason RefusalReason `json:"reason"`
		Object refMessage    `json:"object"`
		Users  []struct {
			Object refMessage `json:"object"`
			Field  string     `json:"field"`
		} `json:"users"`
		Other   *refMessage `json:"other"`
		Message string      `json:"message"`
	} `json:"refusals"`
	Plan struct {
		Review []struct {
			User refMessage `json:"user"`
			Old  refMessage `json:"old"`
			New  refMessage `json:"new"`
		} `json:"review"`
		Steps   []stepMessage `json:"steps"`
		Blocked *struct {
			Reason  string       `json:"reason"`
			Objects []refMessage `json:"objects"`
			Message string       `json:"message"`
		} `json:"blocked"`
	} `json:"plan"`
}

func (draft *Draft) run(ctx context.Context, plan map[string]any) (*draftState, error) {
	if draft.err != nil {
		return nil, draft.err
	}
	if draft.view.message == nil {
		return nil, errors.New("a preview of a draft cannot be changed")
	}
	input := map[string]any{"view": draft.view.message, "edits": append([]map[string]any{}, draft.edits...)}
	if plan != nil {
		input["plan"] = plan
	}
	state := &draftState{}
	if err := draft.view.client.Invoke(ctx, "object_draft", input, state); err != nil {
		return nil, err
	}
	if len(state.Refusals) == 0 {
		return state, nil
	}
	refused := &RefusedError{}
	for _, message := range state.Refusals {
		refusal := Refusal{
			Reason: message.Reason, Object: message.Object.ref(),
			Other: message.Other.optional(), Message: message.Message,
		}
		for _, user := range message.Users {
			refusal.Users = append(refusal.Users, User{user.Object.ref(), user.Field})
		}
		refused.Refusals = append(refused.Refusals, refusal)
	}
	return state, refused
}

// own returns the position of an object from the view of this draft, or of one
// that the draft added. For all other objects it records ErrOtherView.
func (draft *Draft) own(target Object) (int, bool) {
	if target != nil {
		position := target.position()
		if position.holder == holder(draft.view) || position.holder == holder(draft) {
			return position.at, true
		}
	}
	if draft.err == nil {
		draft.err = ErrOtherView
		if target != nil && target.Kind() != "" {
			draft.err = fmt.Errorf("%s: %w", target, ErrOtherView)
		}
	}
	return 0, false
}

func (draft *Draft) edit(edit map[string]any) {
	if draft.err == nil {
		draft.edits = append(draft.edits, edit)
	}
}

func (draft *Draft) change(change string, target Object, details map[string]any) {
	at, ok := draft.own(target)
	if !ok {
		return
	}
	edit := map[string]any{"edit": change, "object": at}
	for name, detail := range details {
		edit[name] = detail
	}
	draft.edit(edit)
}

// add records a new object. The bridge gives new objects the positions after
// those of the view, in the same order.
func (draft *Draft) add(added *record, edit map[string]any) object {
	position := object{draft, len(draft.view.objects) + len(draft.added)}
	if draft.err == nil {
		draft.added = append(draft.added, added)
		draft.edit(edit)
	} else {
		position.holder = nil
	}
	return position
}

func (draft *Draft) record(at int) *record {
	return draft.added[at-len(draft.view.objects)]
}

func (draft *Draft) ref(at int) ObjectRef {
	added := draft.record(at)
	return ObjectRef{Kind: added.Kind, Name: added.Name}
}

func (draft *Draft) usedBy(int) []Use { return nil }

func (draft *Draft) open(at int) Object {
	if at < len(draft.view.objects) {
		return draft.view.open(at)
	}
	position := object{draft, at}
	if make, ok := kinds[draft.record(at).Kind]; ok {
		return make(position)
	}
	return GenericObject{position}
}

type edit struct {
	draft *Draft
	of    object
}

func (e edit) apply(change string, details map[string]any) {
	e.draft.change(change, GenericObject{e.of}, details)
}

func (e edit) set(field string, value any) {
	e.apply("set", map[string]any{"field": field, "value": value})
}

func (e edit) clear(field string) { e.apply("clear", map[string]any{"field": field}) }

func (e edit) link(field string, targets ...Object) {
	positions := make([]int, len(targets))
	for i, target := range targets {
		at, ok := e.draft.own(target)
		if !ok {
			return
		}
		positions[i] = at
	}
	e.apply("link", map[string]any{"field": field, "targets": positions})
}
