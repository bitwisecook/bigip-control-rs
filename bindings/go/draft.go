// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
	"strings"
)

// Draft holds changes to one view. The view itself does not change. Each call
// records one change, and the first mistake is kept for Check and Plan. A draft
// is for one goroutine.
type Draft struct {
	view  *View
	edits []map[string]any
	added []*record
	err   error
}

// Draft starts changing a view.
func (view *View) Draft() *Draft { return &Draft{view: view} }

// User is one use of an object, as plain values.
type User struct {
	Object ObjectRef
	Field  string
}

// RefusalReason says what kind of problem a Refusal is.
type RefusalReason string

const (
	// RefusedInUse means that a deleted object is still linked to.
	RefusedInUse RefusalReason = "in_use"
	// RefusedMayBeInUse means that the name of a deleted object appears in code
	// or in a field that is not described. Use Draft.Reviewed after checking it.
	RefusedMayBeInUse RefusalReason = "may_be_in_use"
	// RefusedNotProved means that something that could use it was not read.
	RefusedNotProved RefusalReason = "not_proved"
	// RefusedNameTaken means that two objects would have one name.
	RefusedNameTaken RefusalReason = "name_taken"
	// RefusedValueTaken means that two objects would have a value that only one
	// can have.
	RefusedValueTaken RefusalReason = "value_taken"
	// RefusedNotVisible means that an object would use one in another partition.
	RefusedNotVisible RefusalReason = "not_visible"
)

// Refusal is one reason why the result of a draft would not be valid.
type Refusal struct {
	Reason RefusalReason
	Object ObjectRef
	// Users are what uses the object, if that is the reason.
	Users []User
	// Other is the second object, if two are in conflict.
	Other   *ObjectRef
	Message string
}

// RefusedError has every reason why the result of a draft would not be valid.
type RefusedError struct{ Refusals []Refusal }

func (err *RefusedError) Error() string {
	messages := make([]string, len(err.Refusals))
	for i, refusal := range err.Refusals {
		messages[i] = refusal.Message
	}
	return strings.Join(messages, "; ")
}

// BlockedError means that no safe order of steps exists.
type BlockedError struct {
	// Reason is still_named, not_proved, cannot_coexist, needs_temporary_name,
	// values_in_loop or only_at_creation.
	Reason string
	// Objects are the ones in the way. For still_named, they have text with the
	// old name of an object. Change it, then call Draft.Reviewed for each.
	Objects []ObjectRef
	Message string
}

func (err *BlockedError) Error() string { return err.Message }

// ChangeAction is what a ChangeStep does.
type ChangeAction string

const (
	// ChangeCreate creates an object, perhaps as a copy of CopyOf.
	ChangeCreate ChangeAction = "create"
	// ChangeMove renames an object in place, to To.
	ChangeMove ChangeAction = "move"
	// ChangeFields sets or clears some fields.
	ChangeFields ChangeAction = "change"
	// ChangeDelete deletes an object and its parts.
	ChangeDelete ChangeAction = "delete"
)

// Setting is what a field becomes. With no value and no links, it is cleared.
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

// Review is code that uses a name which is about to change. Nothing rewrites it.
type Review struct{ User, Old, New ObjectRef }

// ChangePlan has steps in a safe order, and code that a person has to look at
// before they run.
type ChangePlan struct {
	Review []Review
	Steps  []ChangeStep
}

// PlanOptions says what the administrator allows.
type PlanOptions struct {
	// Move lists the kinds that can be renamed in place. Other objects are
	// copied, their users pointed at the copy, and the original deleted.
	Move []string
	// Temporary is added to a name when names change places.
	Temporary string
}

// Rename changes an object's name, for everything that uses it.
func (draft *Draft) Rename(target Object, name string) {
	draft.change("rename", target, map[string]any{"name": name})
}

// MoveFolder renames everything in a folder.
func (draft *Draft) MoveFolder(from, to Folder) {
	draft.edit(map[string]any{"edit": "move_folder", "from": from, "to": to})
}

// Delete deletes an object and its parts.
func (draft *Draft) Delete(target Object) { draft.change("delete", target, nil) }

// Reviewed records that a person checked the names in an object's code.
func (draft *Draft) Reviewed(target Object) { draft.change("reviewed", target, nil) }

// Check returns the first edit that was not accepted, or a RefusedError with
// every reason why the result would not be valid.
func (draft *Draft) Check(ctx context.Context) error {
	_, err := draft.run(ctx, nil)
	return err
}

// Preview returns a view of what the draft would leave, valid or not. Objects
// in it belong to it, and it cannot be changed.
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
		// Only this draft can use an object that it added.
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

// Plan works out a safe order for the changes. Besides the errors of Check, it
// returns a BlockedError if there is no safe order.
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

// run sends the view and the edits to Rust, which checks and orders them.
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

// own gives the position of an object from this draft's view, or added to it.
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

// add records a new object, which takes the next position.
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

// edit is an object that a draft opened.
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
