// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"testing"
	"time"
)

// The one table of error fixtures that goes through every binding.
type fixtureTable struct {
	Cases []struct {
		Name      string          `json:"name"`
		Type      string          `json:"type"`
		Retryable bool            `json:"retryable"`
		Record    json.RawMessage `json:"record"`
		Builtin   struct {
			Go []string `json:"go"`
		} `json:"builtin"`
		Never struct {
			Go []string `json:"go"`
		} `json:"never"`
	} `json:"cases"`
}

var standard = map[string]error{
	"errors.ErrUnsupported":    errors.ErrUnsupported,
	"context.Canceled":         context.Canceled,
	"context.DeadlineExceeded": context.DeadlineExceeded,
	"bigip.ErrInDoubt":         ErrInDoubt,
}

func typeName(err error) string {
	var doubt *InDoubtError
	var partial *PartialError
	var refused *RefusedError
	var problem *Error
	switch {
	case errors.As(err, &doubt):
		return "InDoubtError"
	case errors.As(err, &partial):
		return "PartialError"
	case errors.As(err, &refused):
		return "RefusedError"
	case errors.As(err, &problem):
		if problem.Code == "bigip.view.not-loaded" {
			return "NotLoadedError"
		}
		if errors.Is(err, ErrLostRace) {
			return "LostRaceError"
		}
		for class, name := range map[Class]string{
			ClassInvalid: "InvalidError", ClassUnsupported: "UnsupportedError", ClassMissingInput: "MissingInputError",
			ClassUnauthenticated: "UnauthenticatedError", ClassDenied: "DeniedError", ClassNotFound: "NotFoundError",
			ClassConflict: "ConflictError", ClassStale: "StaleError", ClassUnavailable: "UnavailableError",
			ClassExhausted: "ExhaustedError", ClassDeadline: "DeadlineError", ClassCancelled: "CancelledError",
			ClassIntegrity: "IntegrityError", ClassInternal: "InternalError",
		} {
			if problem.Class == class {
				return name
			}
		}
	}
	return "unknown"
}

func TestEachErrorFixtureHasItsTypeFieldsAndStandardErrors(t *testing.T) {
	data, err := os.ReadFile("../tests/errors.json")
	if err != nil {
		t.Fatal(err)
	}
	var table fixtureTable
	if err := json.Unmarshal(data, &table); err != nil {
		t.Fatal(err)
	}
	for _, c := range table.Cases {
		got := decodeError(c.Record)
		if name := typeName(got); name != c.Type {
			t.Errorf("%s: the type is %s, not %s", c.Name, name, c.Type)
		}
		if Retryable(got) != c.Retryable {
			t.Errorf("%s: Retryable is %v", c.Name, Retryable(got))
		}
		for _, name := range c.Builtin.Go {
			if !errors.Is(got, standard[name]) {
				t.Errorf("%s: errors.Is(err, %s) is false", c.Name, name)
			}
		}
		for _, name := range c.Never.Go {
			if errors.Is(got, standard[name]) {
				t.Errorf("%s: errors.Is(err, %s) is true", c.Name, name)
			}
		}
		var fields struct {
			Device struct {
				Authority string `json:"authority"`
			} `json:"device"`
			Source   string            `json:"source"`
			Attempts []json.RawMessage `json:"attempts"`
			Cause    *struct {
				Code string `json:"code"`
			} `json:"cause"`
		}
		_ = json.Unmarshal(c.Record, &fields)
		var problem *Error
		if errors.As(got, &problem) {
			if problem.Device != fields.Device.Authority || problem.Source != fields.Source || len(problem.Attempts) != len(fields.Attempts) {
				t.Errorf("%s: the fields are %q %q %d", c.Name, problem.Device, problem.Source, len(problem.Attempts))
			}
			if fields.Cause != nil {
				var cause *Error
				if !errors.As(problem.Unwrap(), &cause) || cause.Code != fields.Cause.Code {
					t.Errorf("%s: the cause is %v", c.Name, problem.Unwrap())
				}
			}
		}
		var partial *PartialError
		if errors.As(got, &partial) {
			items := partial.Outcomes()
			if len(items) != 2 || items[0].Err != nil || !Retryable(items[1].Err) || !errors.Is(items[1].Err, ErrUnavailable) {
				t.Errorf("%s: the items are %+v", c.Name, items)
			}
		}
		if c.Name == "exhausted" && (problem == nil || problem.RetryAfter != 30*time.Second) {
			t.Errorf("%s: RetryAfter is not 30 s", c.Name)
		}
	}
}
