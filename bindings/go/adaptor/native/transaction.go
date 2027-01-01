// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"context"
	"sort"
	"time"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// Transaction is a draft bound to a device and its journal. A transaction has
// one owner: a second call at the same time gets the code
// bigip.transaction.busy.
type Transaction struct {
	h         *handle
	problem   error
	device    *handle
	requestID string
}

// Close frees the transaction. A draft without a submit is discarded; a run
// that was submitted continues.
func (tx *Transaction) Close() error {
	tx.h.close()
	return nil
}

// RequestID returns the request ID.
func (tx *Transaction) RequestID() string { return tx.requestID }

// Fail stops the transaction with an error of the program: every later edit,
// preview, qualification and commit returns the first such error. The edits of
// the package objects use it, so a program can ignore the result of each edit.
func (tx *Transaction) Fail(err error) {
	if tx.problem == nil {
		tx.problem = err
	}
}

// Err returns the error of [Transaction.Fail], or nil.
func (tx *Transaction) Err() error { return tx.problem }

// open returns the transaction of the library.
func (tx *Transaction) open() (unsafe.Pointer, error) {
	if tx.problem != nil {
		return nil, tx.problem
	}
	ptr, ok := tx.h.use()
	if !ok {
		return nil, closedError("transaction")
	}
	return ptr, nil
}

// edit runs one edit. It does no I/O.
func (tx *Transaction) edit(key Key, path []string, work func(*C.bigip_transaction, *C.bigip_key, *memory, **C.char, C.size_t, **C.bigip_error) C.bigip_result) error {
	ptr, err := tx.open()
	if err != nil {
		return err
	}
	defer tx.h.done()
	var args memory
	defer args.release()
	made := cKey(&args, key)
	names := args.texts(path, "path")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	result := work((*C.bigip_transaction)(ptr), made, &args, names, C.size_t(len(path)), &problem)
	if args.err != nil {
		C.bigip_error_free(problem)
		return args.err
	}
	if result != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// Set sets a field. The path names the field, such as
// {"members", "/Common/web1:80", "ratio"}. A null is not a value: give the
// field back its default with [Transaction.Clear].
func (tx *Transaction) Set(key Key, path []string, value Value) error {
	if value.kind == PendingValue {
		return argumentError("a pending value goes to Transaction.Pending")
	}
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		data := (*C.bigip_data)(args.alloc(C.sizeof_bigip_data))
		*data = args.data(value)
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_set(ptr, made, names, count, data, problem)
	})
}

// Clear gives a field back its default.
func (tx *Transaction) Clear(key Key, path []string) error {
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, _ *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_clear(ptr, made, names, count, problem)
	})
}

// Pending marks a field for a value that the source gives later. Qualify
// refuses the transaction until a later edit gives the value.
func (tx *Transaction) Pending(key Key, path []string, source string) error {
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		text := args.text(source, "source")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_pending(ptr, made, names, count, text, problem)
	})
}

// fieldValues copies the fields of an add or a converge, in name order.
func fieldValues(args *memory, fields map[string]Value) (*C.bigip_field_value, C.size_t) {
	if len(fields) == 0 {
		return nil, 0
	}
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	values := unsafe.Slice((*C.bigip_field_value)(args.alloc(uintptr(len(names))*C.sizeof_bigip_field_value)), len(names))
	for index, name := range names {
		values[index].name = args.text(name, "field name")
		if field := fields[name]; field.kind == PendingValue {
			values[index].pending = args.text(field.text, "source")
		} else {
			values[index].value = args.data(field)
		}
	}
	return &values[0], C.size_t(len(names))
}

// Add creates an object with these fields. It refuses a [Pending] value: use
// [Transaction.Converge] for one.
func (tx *Transaction) Add(key Key, fields map[string]Value) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		values, count := fieldValues(args, fields)
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_add(ptr, made, values, count, problem)
	})
}

// Delete deletes an object.
func (tx *Transaction) Delete(key Key) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, _ *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_delete(ptr, made, problem)
	})
}

// Activation sets how the change of an owner that traffic uses, a WAF policy
// or an access profile, goes into effect: "copy" or "in-place". With
// "in-place" the store and the apply run before the switch, and
// [Preview.InPlace] lists the owner. An activation for another kind is the
// blocker bigip.activation.kind.
func (tx *Transaction) Activation(key Key, mode string) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		text := args.text(mode, "mode")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_activation(ptr, made, text, problem)
	})
}

// FollowCopies lets an edit of an original change the copy that a switch put in
// its place. Without it, such a change is the blocker bigip.copy.superseded.
// [Transaction.Load] gives the edits the names of the copy, and the preview has
// the warning bigip.copy.followed. It does no I/O.
func (tx *Transaction) FollowCopies() error {
	ptr, err := tx.open()
	if err != nil {
		return err
	}
	defer tx.h.done()
	var problem *C.bigip_error
	if C.bigip_transaction_follow_copies((*C.bigip_transaction)(ptr), &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// Converge makes each managed field have its desired value. A null clears a
// field to a null, and a [Pending] value comes later. A managed field with no
// desired value is cleared, and a field that is not managed does not change. A
// nil managed manages exactly the fields of desired.
func (tx *Transaction) Converge(key Key, desired map[string]Value, managed []string) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		values, count := fieldValues(args, desired)
		var names **C.char
		if managed != nil {
			names = args.texts(managed, "managed field")
			if names == nil {
				// An empty list manages nothing, and is not NULL.
				names = (**C.char)(args.alloc(unsafe.Sizeof((*C.char)(nil))))
			}
		}
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_converge(ptr, made, values, count, names, C.size_t(len(managed)), problem)
	})
}

// Secret sets a field for a secret to a token. Only the driver gets the value,
// from the resolver of the providers, just before the send, and only through a
// driver that verifies the device.
func (tx *Transaction) Secret(key Key, path []string, token secret.SecretToken) error {
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		held := (*C.bigip_secret_token)(args.alloc(C.sizeof_bigip_secret_token))
		held.secret = args.text(token.Secret, "secret")
		held.source = args.optional(token.Source, "source")
		held.version = args.optional(token.Version, "version")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_secret(ptr, made, names, count, held, problem)
	})
}

// Stored returns the stored form of the preview, as JSON with no secret.
// [Device.Restore] makes a transaction from it again.
func (tx *Transaction) Stored() ([]byte, error) {
	ptr, err := tx.open()
	if err != nil {
		return nil, err
	}
	defer tx.h.done()
	var stored *C.char
	var problem *C.bigip_error
	if C.bigip_transaction_stored((*C.bigip_transaction)(ptr), &stored, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_text_free(stored)
	return []byte(C.GoString(stored)), nil
}

// Preview returns the pure preview. It does no I/O.
func (tx *Transaction) Preview() (*Preview, error) {
	ptr, err := tx.open()
	if err != nil {
		return nil, err
	}
	defer tx.h.done()
	var made *C.bigip_preview
	var problem *C.bigip_error
	if C.bigip_transaction_preview((*C.bigip_transaction)(ptr), &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return preview(made), nil
}

// Check returns every reason why the end result of the edits is not valid. It
// does no I/O.
func (tx *Transaction) Check() ([]error, error) {
	ptr, err := tx.open()
	if err != nil {
		return nil, err
	}
	defer tx.h.done()
	var list *C.bigip_errors
	var problem *C.bigip_error
	if C.bigip_transaction_check((*C.bigip_transaction)(ptr), &list, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_errors_free(list)
	problems := make([]error, C.bigip_errors_count(list))
	for index := range problems {
		problems[index] = lent(C.bigip_errors_at(list, C.size_t(index)))
	}
	return problems, nil
}

// AcceptIrreversible accepts the steps that have no inverse, which
// [Preview.Irreversible] lists. Without it, Submit and Commit refuse them with
// the code bigip.qualify.irreversible.
func (tx *Transaction) AcceptIrreversible() error {
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_accept_irreversible(ptr, problem)
	})
}

// SetAudit chooses when the run audits its result.
func (tx *Transaction) SetAudit(policy string) error {
	var args memory
	defer args.release()
	value := args.text(policy, "audit policy")
	if args.err != nil {
		return args.err
	}
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_set_audit(ptr, value, problem)
	})
}

// AcceptOrdered accepts an ordered plan: a change that no single driver in the
// [Drivers] of the device carries runs as the groups that [Preview.Groups] lists,
// each in its own native transaction, not as one switch. Without it, Submit,
// Commit and Prepare refuse such a plan with the code bigip.plan.ordered.
func (tx *Transaction) AcceptOrdered() error {
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_accept_ordered(ptr, problem)
	})
}

// ForbidIrreversible refuses each step that has no inverse, also after an
// accept, with the code bigip.call.irreversible.
func (tx *Transaction) ForbidIrreversible() error {
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_forbid_irreversible(ptr, problem)
	})
}

func (tx *Transaction) setting(work func(*C.bigip_transaction, **C.bigip_error) C.bigip_result) error {
	ptr, err := tx.open()
	if err != nil {
		return err
	}
	defer tx.h.done()
	var problem *C.bigip_error
	if work((*C.bigip_transaction)(ptr), &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// lent returns the error for a C error that another object lends.
func lent(problem *C.bigip_error) error {
	if problem == nil {
		return nil
	}
	return wire.Failure([]byte(C.GoString(C.bigip_error_record(problem))))
}

// wait runs one wait on the transaction.
func (tx *Transaction) wait(ctx context.Context,
	work func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result,
) (unsafe.Pointer, error) {
	ptr, err := tx.open()
	if err != nil {
		return nil, err
	}
	return wait(ctx, []*handle{tx.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return work((*C.bigip_transaction)(ptr), call, out, problem)
		})
}

// Load reads the baseline of each object that the edits name.
func (tx *Transaction) Load(ctx context.Context) error {
	_, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, _ *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_load(ptr, call, problem)
	})
	return err
}

// Compare runs AS3 comparison and loads the baseline. AS3 can record state on
// the device, so the caller needs write permission.
func (tx *Transaction) Compare(ctx context.Context) error {
	_, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, _ *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_compare(ptr, call, problem)
	})
	return err
}

// Qualify reads the footprint again and checks it. It has no effect.
func (tx *Transaction) Qualify(ctx context.Context) (*Preview, error) {
	found, err := tx.wait(ctx,
		func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_transaction_qualify(ptr, call, (**C.bigip_preview)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	return preview((*C.bigip_preview)(found)), nil
}

// Submit qualifies and admits the change with its request ID. It returns an
// owned [Run]. Use [Run.Outcome] to wait for the outcome.
func (tx *Transaction) Submit(ctx context.Context) (*Run, error) {
	found, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_submit(ptr, call, (**C.bigip_run)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newRun((*C.bigip_run)(found)), nil
}

// Commit submits, then waits for the outcome. A [WaitError] can carry the ID of
// an admitted run. Use [Transaction.Run] to get that run and [Run.Outcome] to
// continue it with a fresh context.
func (tx *Transaction) Commit(ctx context.Context) (*Outcome, error) {
	found, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_commit(ptr, call, (**C.bigip_outcome)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newOutcome((*C.bigip_outcome)(found)), nil
}

// Prepare locks, runs each step before the switch, and stops before it. The
// [Prepared] handle renews the locks until [Prepared.Commit],
// [Prepared.Stop], its Close or the hold limit.
func (tx *Transaction) Prepare(ctx context.Context) (*Prepared, error) {
	found, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_prepare(ptr, call, (**C.bigip_prepared)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newPrepared((*C.bigip_prepared)(found)), nil
}

// SetOwner makes the transaction change objects for an owner. A claim of
// another owner is a blocker. Without an owner, the transaction changes only
// objects that have no claim. It does no I/O.
func (tx *Transaction) SetOwner(owner string) error {
	var args memory
	defer args.release()
	text := args.text(owner, "owner")
	if args.err != nil {
		return args.err
	}
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_set_owner(ptr, text, problem)
	})
}

// SetHoldLimit sets how long a prepared transaction waits for the program
// before it aborts. The library counts whole seconds, so a part of a second
// counts as one second. A negative limit is an error.
func (tx *Transaction) SetHoldLimit(limit time.Duration) error {
	if limit < 0 {
		return argumentError("a hold limit is not negative")
	}
	seconds := uint64(limit / time.Second)
	if limit%time.Second != 0 {
		seconds++
	}
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_set_hold_limit(ptr, C.uint64_t(seconds), problem)
	})
}

// Run returns an owned handle for the admitted run and reports whether it is
// available. It reads no device configuration. Close the handle after use.
// [Adaptor.RunForRequest] can find the run without this transaction handle.
func (tx *Transaction) Run() (*Run, bool) {
	ptr, ok := tx.h.use()
	if !ok {
		return nil, false
	}
	defer tx.h.done()
	var run *C.bigip_run
	if !C.bigip_transaction_run((*C.bigip_transaction)(ptr), &run) || run == nil {
		return nil, false
	}
	return newRun(run), true
}
