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
	"encoding/json"
	"runtime"
	"unsafe"
)

// Estate shares the adaptor's management endpoints and execution journal.
type Estate struct{ h *handle }

// Estate opens an estate without a DNS traffic-switch definition. It does no I/O.
func (adaptor *Adaptor) Estate() (*Estate, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	defer adaptor.h.done()
	var estate *C.bigip_estate
	var problem *C.bigip_error
	if C.bigip_estate_open((*C.bigip_adaptor)(ptr), nil, 0, &estate, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	opened := &Estate{newHandle(unsafe.Pointer(estate), func(p unsafe.Pointer) { C.bigip_estate_free((*C.bigip_estate)(p)) })}
	runtime.SetFinalizer(opened, (*Estate).Close)
	return opened, nil
}

// Close frees the estate handle.
func (estate *Estate) Close() error {
	estate.h.close()
	return nil
}

// ConfigSyncTarget binds the complete authority inventory to an expected revision.
type ConfigSyncTarget struct {
	Group    string             `json:"group"`
	Peers    map[string]string  `json:"peers"`
	Expected ConfigSyncRevision `json:"expected"`
}

// ConfigSyncIntent defines a reviewed manual push of the writer revision.
type ConfigSyncIntent struct {
	Writer   string             `json:"writer"`
	Previous ConfigSyncRevision `json:"previous"`
	Target   ConfigSyncTarget   `json:"target"`
}

// ConfigSyncEvidence is the readback from every expected endpoint.
type ConfigSyncEvidence struct {
	Expected  ConfigSyncRevision         `json:"expected"`
	Peers     map[string]ConfigSyncGroup `json:"peers"`
	Converged bool                       `json:"converged"`
}

// ConfigSyncPreview reports the peer preconditions of a manual push.
type ConfigSyncPreview struct {
	Intent                ConfigSyncIntent   `json:"intent"`
	Evidence              ConfigSyncEvidence `json:"evidence"`
	Blocked               map[string]string  `json:"blocked"`
	ReceivingPeersCanSave bool               `json:"receiving_peers_can_save"`
	Ready                 bool               `json:"ready"`
}

// ConfigSyncRecord records one journalled request. Acknowledgement and
// convergence describe different observations.
type ConfigSyncRecord struct {
	ID           string              `json:"id"`
	Intent       ConfigSyncIntent    `json:"intent"`
	State        string              `json:"state"`
	Acknowledged bool                `json:"acknowledged"`
	Evidence     *ConfigSyncEvidence `json:"evidence"`
}

// PreviewConfigSync inspects each configured peer for the reviewed preconditions.
func (estate *Estate) PreviewConfigSync(ctx context.Context, intent ConfigSyncIntent) (ConfigSyncPreview, error) {
	encoded, err := json.Marshal(intent)
	var result ConfigSyncPreview
	if err != nil {
		return result, err
	}
	args := &memory{}
	input := args.text(string(encoded), "ConfigSync intent")
	err = estate.configSyncJSON(ctx, args, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_config_sync_preview(ptr, input, call, out, problem)
		})
	return result, err
}

// ApplyConfigSync applies or resumes a reviewed push. Reuse its request ID
// and intent after an uncertain result to recover by readback.
func (estate *Estate) ApplyConfigSync(ctx context.Context, requestID string, intent ConfigSyncIntent, acceptReceivingSave bool) (ConfigSyncRecord, error) {
	encoded, err := json.Marshal(intent)
	var result ConfigSyncRecord
	if err != nil {
		return result, err
	}
	args := &memory{}
	request := args.text(requestID, "ConfigSync request ID")
	input := args.text(string(encoded), "ConfigSync intent")
	err = estate.configSyncJSON(ctx, args, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_config_sync_apply(ptr, request, input, C.bool(acceptReceivingSave), call, out, problem)
		})
	return result, err
}

// ConfigSyncStatus reads a request from the journal. Missing records return nil.
func (estate *Estate) ConfigSyncStatus(ctx context.Context, requestID string) (*ConfigSyncRecord, error) {
	var result *ConfigSyncRecord
	args := &memory{}
	request := args.text(requestID, "ConfigSync request ID")
	err := estate.configSyncJSON(ctx, args, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_config_sync_status(ptr, request, call, out, problem)
		})
	return result, err
}

func (estate *Estate) configSyncJSON(ctx context.Context, args *memory, result any,
	run func(*C.bigip_estate, *C.bigip_call, **C.char, **C.bigip_error) C.bigip_result,
) error {
	ptr, ok := estate.h.use()
	if !ok {
		args.release()
		return closedError("estate")
	}
	raw, err := wait(ctx, []*handle{estate.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return run((*C.bigip_estate)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return err
	}
	text := (*C.char)(raw)
	defer C.bigip_text_free(text)
	return json.Unmarshal([]byte(goText(text)), result)
}
