// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"strings"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

// Class is the class of an [Error] in the taxonomy. A program handles a class,
// not a code. The set is open: a class that this version does not know keeps
// its text, and is never retryable.
type Class string

// The classes of the taxonomy.
const (
	ClassInvalid         Class = "invalid"
	ClassUnsupported     Class = "unsupported"
	ClassMissingInput    Class = "missing-input"
	ClassUnauthenticated Class = "unauthenticated"
	ClassDenied          Class = "denied"
	ClassNotFound        Class = "not-found"
	ClassConflict        Class = "conflict"
	ClassStale           Class = "stale"
	ClassRefused         Class = "refused"
	ClassUnavailable     Class = "unavailable"
	ClassExhausted       Class = "exhausted"
	ClassDeadline        Class = "deadline"
	ClassCancelled       Class = "cancelled"
	ClassIntegrity       Class = "integrity"
	ClassInternal        Class = "internal"
)

// Sentinels for errors.Is. Each class has one. [Error.Is] matches the sentinel
// of its class, so errors.Is works through wraps.
var (
	ErrInvalid         = errors.New("bigip: invalid")
	ErrUnsupported     = errors.New("bigip: unsupported")
	ErrMissingInput    = errors.New("bigip: missing input")
	ErrUnauthenticated = errors.New("bigip: unauthenticated")
	ErrDenied          = errors.New("bigip: denied")
	ErrNotFound        = errors.New("bigip: not found")
	ErrConflict        = errors.New("bigip: conflict")
	ErrStale           = errors.New("bigip: stale")
	ErrRefused         = errors.New("bigip: refused")
	ErrUnavailable     = errors.New("bigip: unavailable")
	ErrExhausted       = errors.New("bigip: exhausted")
	ErrDeadline        = errors.New("bigip: deadline")
	ErrCancelled       = errors.New("bigip: cancelled")
	ErrIntegrity       = errors.New("bigip: integrity")
	ErrInternal        = errors.New("bigip: internal")

	// ErrLostRace matches an attempt of a different run that committed the
	// same fence. Its class is conflict, so ErrConflict also matches it.
	ErrLostRace = errors.New("bigip: lost race")
	// ErrInDoubt matches an [InDoubtError], and nothing else does.
	ErrInDoubt = errors.New("bigip: in doubt")
	// ErrPartial matches a [PartialError].
	ErrPartial = errors.New("bigip: partial")
)

var sentinels = map[Class]error{
	ClassInvalid: ErrInvalid, ClassUnsupported: ErrUnsupported, ClassMissingInput: ErrMissingInput,
	ClassUnauthenticated: ErrUnauthenticated, ClassDenied: ErrDenied, ClassNotFound: ErrNotFound,
	ClassConflict: ErrConflict, ClassStale: ErrStale, ClassRefused: ErrRefused,
	ClassUnavailable: ErrUnavailable, ClassExhausted: ErrExhausted, ClassDeadline: ErrDeadline,
	ClassCancelled: ErrCancelled, ClassIntegrity: ErrIntegrity, ClassInternal: ErrInternal,
}

// Error is one error of the taxonomy. It holds the structured fields. Use
// errors.Is with a sentinel, such as [ErrNotFound], to handle a class. Use
// [Retryable] to decide on a second try.
//
// An error of a class refused is a [*RefusedError], an effect that was possibly
// applied is an [*InDoubtError], and a result with some failed items is a
// [*PartialError]. These are separate types for errors.As.
type Error struct {
	// Code is stable and has a namespace, such as bigip.preview.changed.
	Code string
	// Class is the class of the taxonomy.
	Class Class
	// Message is one line for people. It never holds the value of a secret.
	Message string
	// Retry is the advice: never, refresh, after-delay, inspect-attempt or
	// operator-action.
	Retry string
	// RetryAfter is the delay of after-delay advice, or 0.
	RetryAfter time.Duration
	// Delivery is what the transport reported: not-sent, maybe-delivered or
	// answered.
	Delivery string
	// Winner is the run that won a lost race, or empty.
	Winner string
	// Run is the run of a wait that stopped after admission, or empty.
	Run string
	// NativeStatus is the HTTP status of the device, or 0.
	NativeStatus int
	// Operation is the name of the operation, such as adaptor.commit, or empty.
	Operation string
	// Target is the object or the field that the error is about, or empty.
	Target string
	// Device is the authority of the device, or empty.
	Device string
	// Source is the layer and the driver, such as driver:rest, or empty.
	Source string
	// Attempts are the failed tries of the exchange, oldest first.
	Attempts []Try
	// Record is the whole record as JSON.
	Record json.RawMessage

	lostRace  bool
	retryable bool
	cause     error
}

// Error returns the code and the message.
func (err *Error) Error() string { return err.Code + ": " + err.Message }

// Unwrap returns the cause, or nil.
func (err *Error) Unwrap() error { return err.cause }

// Retryable is true only if the class and the delivery permit a second try of
// the same request.
func (err *Error) Retryable() bool { return err.retryable }

// Is matches the sentinel of the class, ErrLostRace for a lost race, and the
// standard error of the same meaning: errors.ErrUnsupported and
// context.Canceled.
func (err *Error) Is(target error) bool {
	switch target {
	case nil:
		return false
	case ErrLostRace:
		return err.lostRace
	case errors.ErrUnsupported:
		return err.Class == ClassUnsupported
	case context.Canceled:
		return err.Class == ClassCancelled
	case context.DeadlineExceeded:
		return err.Class == ClassDeadline
	case fs.ErrNotExist:
		return err.Class == ClassNotFound && strings.HasPrefix(err.Code, "bigip.file.")
	case fs.ErrExist:
		return err.Class == ClassConflict && strings.HasPrefix(err.Code, "bigip.file.")
	case fs.ErrPermission:
		return err.Class == ClassDenied && strings.HasPrefix(err.Code, "bigip.file.")
	}
	return sentinels[err.Class] == target
}

// RefusedError is a change that the device examined and refused. It unwraps
// to its [*Error], so errors.Is(err, ErrRefused) is true.
type RefusedError struct {
	// MessageID is the native message ID of the device, or empty.
	MessageID string

	problem *Error
}

// Error returns the code and the message.
func (err *RefusedError) Error() string { return err.problem.Error() }

// Unwrap returns the error with the fields.
func (err *RefusedError) Unwrap() error { return err.problem }

// InDoubtError says that an effect was possibly applied. Keep the run ID, and
// call the outcome of the run later. Never send the change again.
//
// It unwraps only to [ErrInDoubt]. Thus it never matches a class, a timeout or
// a network error, and [Retryable] is false for it.
type InDoubtError struct {
	// Run is the ID of the run.
	Run string
	// Attempt is an opaque reference to the attempt.
	Attempt string

	last *Error
}

// Error returns the run and the message of the last attempt.
func (err *InDoubtError) Error() string {
	return fmt.Sprintf("in doubt: run %s: %s", err.Run, err.last.Error())
}

// Unwrap returns ErrInDoubt.
func (err *InDoubtError) Unwrap() error { return ErrInDoubt }

// LastAttempt returns the class, the delivery and the cause of the last try.
func (err *InDoubtError) LastAttempt() *Error { return err.last }

// PartialError says that some items failed and others succeeded. It has no
// Unwrap: [PartialError.Outcomes] gives each item.
type PartialError struct {
	problem  *Error
	outcomes []PartialOutcome
}

// PartialOutcome is the result of one item: Err is nil if the item succeeded.
type PartialOutcome struct {
	Name string
	Err  error
}

// Error returns the code and the message.
func (err *PartialError) Error() string { return "partial: " + err.problem.Error() }

// Is matches ErrPartial only.
func (err *PartialError) Is(target error) bool { return target == ErrPartial }

// Problem returns the fields of the error.
func (err *PartialError) Problem() *Error { return err.problem }

// Outcomes returns the result of each item.
func (err *PartialError) Outcomes() []PartialOutcome {
	return append([]PartialOutcome(nil), err.outcomes...)
}

// Retryable is the one retry question. It is true only if the same call can run
// again. It is false for an [*InDoubtError], a [*PartialError], an error of the
// class integrity or internal, and an error that is not of this library.
func Retryable(err error) bool {
	var doubt *InDoubtError
	var partial *PartialError
	if errors.As(err, &doubt) || errors.As(err, &partial) {
		return false
	}
	var problem *Error
	return errors.As(err, &problem) && problem.Retryable()
}

// Try is one failed try of an exchange.
type Try struct {
	// At is the time in milliseconds since the epoch.
	At int64 `json:"at"`
	// Class is the class of the try.
	Class Class `json:"class"`
	// Delivery is what the transport reported for the try.
	Delivery string `json:"delivery"`
	// Code is the code of the try.
	Code string `json:"code"`
}

// record is the error record of the library, as the bridge and the C ABI give
// it.
type record struct {
	Kind    string `json:"kind"`
	Class   Class  `json:"class"`
	Code    string `json:"code"`
	Message string `json:"message"`
	Retry   struct {
		Advice  string `json:"advice"`
		Seconds int64  `json:"seconds"`
	} `json:"retry"`
	Delivery  string `json:"delivery"`
	Operation struct {
		Name string `json:"name"`
	} `json:"operation"`
	Target struct {
		Object string `json:"object"`
	} `json:"target"`
	Device struct {
		Authority string `json:"authority"`
	} `json:"device"`
	Source    string          `json:"source"`
	Attempts  []Try           `json:"attempts"`
	Cause     json.RawMessage `json:"cause"`
	Retryable bool            `json:"retryable"`
	Run       string          `json:"run"`
	Attempt   string          `json:"attempt"`
	Winner    string          `json:"winner"`
	Native    struct {
		Status    int    `json:"status"`
		MessageID string `json:"message_id"`
	} `json:"native"`
	Outcomes []json.RawMessage `json:"outcomes"`
}

// decodeError makes the error of a record.
func decodeError(data []byte) error {
	var fields record
	if err := json.Unmarshal(data, &fields); err != nil {
		return &Error{Code: "bigip.go.record", Class: ClassInternal, Message: "the error record is not valid JSON", cause: err}
	}
	problem := &Error{
		Code: fields.Code, Class: fields.Class, Message: fields.Message, Retry: fields.Retry.Advice,
		RetryAfter: time.Duration(fields.Retry.Seconds) * time.Second,
		Delivery:   fields.Delivery, Winner: fields.Winner, NativeStatus: fields.Native.Status,
		Operation: fields.Operation.Name, Target: fields.Target.Object, Device: fields.Device.Authority,
		Source: fields.Source, Attempts: fields.Attempts,
		Record: append(json.RawMessage(nil), data...), lostRace: fields.Kind == "lost-race",
	}
	if len(fields.Cause) > 0 && string(fields.Cause) != "null" {
		problem.cause = decodeError(fields.Cause)
	}
	switch fields.Class {
	case ClassIntegrity, ClassInternal:
	default:
		_, known := sentinels[fields.Class]
		problem.retryable = known && fields.Retryable
	}
	switch fields.Kind {
	case "in-doubt":
		problem.retryable = false
		return &InDoubtError{Run: fields.Run, Attempt: fields.Attempt, last: problem}
	case "partial":
		problem.retryable = false
		partial := &PartialError{problem: problem}
		for _, item := range fields.Outcomes {
			var pair []json.RawMessage
			var name string
			if json.Unmarshal(item, &pair) != nil || len(pair) != 2 || json.Unmarshal(pair[0], &name) != nil {
				continue
			}
			outcome := PartialOutcome{Name: name}
			if string(pair[1]) != "null" {
				outcome.Err = decodeError(pair[1])
			}
			partial.outcomes = append(partial.outcomes, outcome)
		}
		return partial
	}
	if fields.Kind != "lost-race" {
		problem.Run = fields.Run
	}
	if fields.Class == ClassRefused {
		return &RefusedError{MessageID: fields.Native.MessageID, problem: problem}
	}
	return problem
}

func init() { wire.Failure = decodeError }
