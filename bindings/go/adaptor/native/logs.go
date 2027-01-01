// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"math"
	"runtime"
	"sync"
	"time"
	"unsafe"
)

// LogSource is the native file selected by the host.
type LogSource uint32

const (
	LogAudit LogSource = C.BIGIP_LOG_AUDIT
	LogLTM   LogSource = C.BIGIP_LOG_LTM
)

// LogOrigin identifies the verified device and file feeding a log reader.
type LogOrigin struct {
	Source    LogSource
	Authority string
	Member    string
	Version   string
	Build     string
}

// LogKind identifies a configuration, monitor, session, or continuity signal.
type LogKind uint32

const (
	LogCreated         LogKind = C.BIGIP_LOG_CREATED
	LogModified        LogKind = C.BIGIP_LOG_MODIFIED
	LogDeleted         LogKind = C.BIGIP_LOG_DELETED
	LogRenamed         LogKind = C.BIGIP_LOG_RENAMED
	LogMonitorUp       LogKind = C.BIGIP_LOG_MONITOR_UP
	LogMonitorDown     LogKind = C.BIGIP_LOG_MONITOR_DOWN
	LogMonitorChecking LogKind = C.BIGIP_LOG_MONITOR_CHECKING
	LogMonitorUnknown  LogKind = C.BIGIP_LOG_MONITOR_UNKNOWN
	LogSessionEnabled  LogKind = C.BIGIP_LOG_SESSION_ENABLED
	LogSessionDisabled LogKind = C.BIGIP_LOG_SESSION_DISABLED
	LogSessionUnknown  LogKind = C.BIGIP_LOG_SESSION_UNKNOWN
	LogInterrupted     LogKind = C.BIGIP_LOG_INTERRUPTED
	LogOversizeFrame   LogKind = C.BIGIP_LOG_OVERSIZE_FRAME
)

// LogEvidence is an owned hint or gap. Empty identifiers indicate that the
// evidence has no value for that field.
type LogEvidence struct {
	Kind   LogKind
	Code   string
	Pool   string
	Member string
}

// LogBatch owns all the evidence from one chunk or interruption. ReceivedAt
// records the host receipt time at millisecond precision.
type LogBatch struct {
	Origin     LogOrigin
	ReceivedAt time.Time
	Evidence   []LogEvidence
}

// LogReader decodes native newline-framed log input in process. Call Close
// when finished. Feed bytes in stream order. The zero value is closed.
type LogReader struct {
	state *logReaderState
}

type logReaderState struct {
	mu  sync.Mutex
	raw *C.bigip_log_reader
}

// NewLogReader copies the origin supplied by the host and starts at a record
// boundary.
func NewLogReader(origin LogOrigin) (*LogReader, error) {
	if err := checkABI(); err != nil {
		return nil, err
	}
	var args memory
	defer args.release()
	input := C.bigip_log_origin{
		source:    C.uint32_t(origin.Source),
		authority: args.text(origin.Authority, "log authority"),
		member:    args.text(origin.Member, "log member"),
		version:   args.text(origin.Version, "log version"),
		build:     args.text(origin.Build, "log build"),
	}
	if args.err != nil {
		return nil, args.err
	}
	var ptr *C.bigip_log_reader
	var problem *C.bigip_error
	if C.bigip_log_reader_new(&input, &ptr, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	state := &logReaderState{raw: ptr}
	runtime.SetFinalizer(state, (*logReaderState).close)
	return &LogReader{state: state}, nil
}

// Close frees the native reader. Earlier batches remain valid.
func (reader *LogReader) Close() {
	if reader != nil && reader.state != nil {
		reader.state.close()
	}
}

func (state *logReaderState) close() {
	state.mu.Lock()
	defer state.mu.Unlock()
	C.bigip_log_reader_free(state.raw)
	state.raw = nil
}

// Push supplies at most 16 KiB and delivers evidence for complete records.
func (reader *LogReader) Push(data []byte, receivedAt time.Time) (LogBatch, error) {
	return reader.read(receivedAt, func(ptr *C.bigip_log_reader, millis C.uint64_t, out **C.bigip_log_batch, problem **C.bigip_error) C.uint32_t {
		return C.bigip_log_reader_push(ptr, (*C.uint8_t)(unsafe.Pointer(unsafe.SliceData(data))),
			C.size_t(len(data)), millis, out, problem)
	})
}

// Interrupted discards a partial record and returns a gap covering the lost
// continuity. Resume at the start of a fresh record.
func (reader *LogReader) Interrupted(receivedAt time.Time) (LogBatch, error) {
	return reader.read(receivedAt, func(ptr *C.bigip_log_reader, millis C.uint64_t, out **C.bigip_log_batch, problem **C.bigip_error) C.uint32_t {
		return C.bigip_log_reader_interrupted(ptr, millis, out, problem)
	})
}

func (reader *LogReader) read(receivedAt time.Time, call func(*C.bigip_log_reader, C.uint64_t, **C.bigip_log_batch, **C.bigip_error) C.uint32_t) (LogBatch, error) {
	if reader == nil || reader.state == nil {
		return LogBatch{}, closedError("log reader")
	}
	state := reader.state
	state.mu.Lock()
	defer state.mu.Unlock()
	if state.raw == nil {
		return LogBatch{}, closedError("log reader")
	}
	seconds := receivedAt.Unix()
	millis := uint64(receivedAt.Nanosecond() / 1e6)
	if seconds < 0 || uint64(seconds) > (math.MaxUint64-millis)/1000 {
		return LogBatch{}, argumentError("log receipt time is outside the native Unix millisecond range")
	}
	timestamp := uint64(seconds)*1000 + millis
	var batch *C.bigip_log_batch
	var problem *C.bigip_error
	if call(state.raw, C.uint64_t(timestamp), &batch, &problem) != C.BIGIP_SUCCEEDED {
		return LogBatch{}, failure(problem)
	}
	defer C.bigip_log_batch_free(batch)
	var origin C.bigip_log_origin
	if !C.bigip_log_batch_origin(batch, &origin) {
		return LogBatch{}, failure(nil)
	}
	at := uint64(C.bigip_log_batch_received_at_ms(batch))
	count := C.bigip_log_batch_count(batch)
	result := LogBatch{
		Origin: LogOrigin{
			Source: LogSource(origin.source), Authority: goText(origin.authority),
			Member: goText(origin.member), Version: goText(origin.version), Build: goText(origin.build),
		},
		ReceivedAt: time.Unix(int64(at/1000), int64(at%1000)*1e6).UTC(),
		Evidence:   make([]LogEvidence, 0, count),
	}
	for index := range count {
		var event C.bigip_log_evidence
		if !C.bigip_log_batch_at(batch, index, &event) {
			return LogBatch{}, failure(nil)
		}
		result.Evidence = append(result.Evidence, LogEvidence{
			Kind: LogKind(event.kind), Code: goText(event.code), Pool: goText(event.pool),
			Member: goText(event.member),
		})
	}
	return result, nil
}
