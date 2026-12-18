// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"errors"
	"fmt"
	"testing"
)

func TestAClassMatchesItsSentinel(t *testing.T) {
	err := fmt.Errorf("wrapped: %w", decodeError([]byte(
		`{"kind":"error","class":"stale","code":"bigip.preview.changed","message":"the baseline changed","retry":{"advice":"refresh"},"delivery":"not-sent","retryable":false}`)))
	var problem *Error
	if !errors.As(err, &problem) || problem.Code != "bigip.preview.changed" || problem.Class != ClassStale || problem.Retry != "refresh" {
		t.Fatalf("decoded %#v", problem)
	}
	if !errors.Is(err, ErrStale) || errors.Is(err, ErrConflict) || Retryable(err) {
		t.Fatal("a stale error matches the wrong sentinels")
	}
	retry := decodeError([]byte(`{"kind":"error","class":"unavailable","code":"bigip.driver.failed","message":"no answer","delivery":"not-sent","retryable":true}`))
	if !Retryable(retry) || !errors.Is(retry, ErrUnavailable) {
		t.Fatal("an unavailable error that was not sent is not retryable")
	}
	unsupported := decodeError([]byte(`{"kind":"error","class":"unsupported","code":"bigip.x","message":"no"}`))
	if !errors.Is(unsupported, errors.ErrUnsupported) {
		t.Fatal("an unsupported error does not match errors.ErrUnsupported")
	}
	cancelled := decodeError([]byte(`{"kind":"error","class":"cancelled","code":"bigip.x","message":"stop"}`))
	if !errors.Is(cancelled, context.Canceled) || errors.Is(cancelled, context.DeadlineExceeded) {
		t.Fatal("a cancelled error does not match context.Canceled only")
	}
	unknown := decodeError([]byte(`{"kind":"error","class":"brand-new","code":"bigip.x","message":"new","retryable":true}`))
	if Retryable(unknown) {
		t.Fatal("a class that is not known is retryable")
	}
}

func TestAnErrorInDoubtIsNeverRetryable(t *testing.T) {
	err := decodeError([]byte(`{"kind":"in-doubt","class":"unavailable","code":"bigip.driver.failed","message":"no answer",
		"delivery":"maybe-delivered","retryable":false,"run":"run-1","attempt":"a-7","last_attempt":{"class":"unavailable"}}`))
	var doubt *InDoubtError
	if !errors.As(err, &doubt) || doubt.Run != "run-1" || doubt.Attempt != "a-7" || doubt.LastAttempt().Class != ClassUnavailable {
		t.Fatalf("decoded %#v", err)
	}
	var problem *Error
	if !errors.Is(err, ErrInDoubt) || errors.Is(err, ErrUnavailable) || errors.As(err, &problem) ||
		errors.Is(err, context.DeadlineExceeded) || Retryable(err) {
		t.Fatal("an error in doubt matches a class or is retryable")
	}
}

func TestALostRaceAndAPartialError(t *testing.T) {
	lost := decodeError([]byte(`{"kind":"lost-race","class":"conflict","code":"bigip.fence.lost","message":"lost","winner":"run-2"}`))
	var problem *Error
	if !errors.Is(lost, ErrLostRace) || !errors.Is(lost, ErrConflict) || !errors.As(lost, &problem) || problem.Winner != "run-2" {
		t.Fatalf("decoded %#v", lost)
	}
	partial := decodeError([]byte(`{"kind":"partial","class":"refused","code":"bigip.estate.partial","message":"some failed",
		"retryable":true,"outcomes":[["east-a",null],["east-b",{"kind":"error","class":"refused","code":"bigip.device.refused","message":"no","native":{"message_id":"01020066"}}]]}`))
	var items *PartialError
	if !errors.As(partial, &items) || !errors.Is(partial, ErrPartial) || errors.Is(partial, ErrRefused) || Retryable(partial) {
		t.Fatalf("decoded %#v", partial)
	}
	outcomes := items.Outcomes()
	var refused *RefusedError
	if len(outcomes) != 2 || outcomes[0].Err != nil || !errors.As(outcomes[1].Err, &refused) ||
		refused.MessageID != "01020066" || !errors.Is(outcomes[1].Err, ErrRefused) {
		t.Fatalf("outcomes %#v", outcomes)
	}
}
