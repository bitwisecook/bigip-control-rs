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
	"time"
	"unsafe"
)

// Estate shares the adaptor's management endpoints and execution journal.
type Estate struct{ h *handle }

// Estate opens an estate without a DNS traffic-switch definition. It does no I/O.
func (adaptor *Adaptor) Estate() (*Estate, error) {
	return adaptor.EstateWithServingPaths(nil)
}

// EstateListener identifies the listener of one cohort on an authority.
type EstateListener struct {
	Authority     string
	VirtualServer string
}

// EstateCohort is a DNS pool and the listeners that serve it.
type EstateCohort struct {
	Pool      string
	Listeners []EstateListener
}

// EstateServingPath is a Wide IP with two cohorts on one DNS authority.
type EstateServingPath struct {
	Name    string
	DNS     string
	WideIP  string
	Cohorts [2]EstateCohort
}

// EstateWithServingPaths opens an estate with reviewed DNS traffic paths.
// The paths are copied and opening the estate does no device I/O.
func (adaptor *Adaptor) EstateWithServingPaths(paths []EstateServingPath) (*Estate, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	defer adaptor.h.done()
	var args memory
	defer args.release()
	native := args.servingPaths(paths)
	if args.err != nil {
		return nil, args.err
	}
	var estate *C.bigip_estate
	var problem *C.bigip_error
	if C.bigip_estate_open((*C.bigip_adaptor)(ptr), native, C.size_t(len(paths)), &estate, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	opened := &Estate{newHandle(unsafe.Pointer(estate), func(p unsafe.Pointer) { C.bigip_estate_free((*C.bigip_estate)(p)) })}
	runtime.SetFinalizer(opened, (*Estate).Close)
	return opened, nil
}

func (args *memory) servingPaths(paths []EstateServingPath) *C.bigip_estate_serving_path {
	if len(paths) == 0 {
		return nil
	}
	native := (*C.bigip_estate_serving_path)(args.alloc(uintptr(len(paths)) * C.sizeof_bigip_estate_serving_path))
	items := unsafe.Slice(native, len(paths))
	for i, path := range paths {
		item := &items[i]
		item.name = args.text(path.Name, "serving path")
		item.dns = args.text(path.DNS, "DNS authority")
		item.wide_ip = args.text(path.WideIP, "Wide IP")
		for index, source := range path.Cohorts {
			cohort := &item.cohorts[index]
			cohort.pool = args.text(source.Pool, "DNS pool")
			count := len(source.Listeners)
			if count == 0 {
				continue
			}
			listeners := (*C.bigip_estate_listener)(args.alloc(uintptr(count) * C.sizeof_bigip_estate_listener))
			cohort.listeners = listeners
			cohort.listener_count = C.size_t(count)
			nativeListeners := unsafe.Slice(listeners, count)
			for j, listener := range source.Listeners {
				nativeListeners[j].authority = args.text(listener.Authority, "listener authority")
				nativeListeners[j].virtual_server = args.text(listener.VirtualServer, "virtual server")
			}
		}
	}
	return native
}

// Close frees the estate handle.
func (estate *Estate) Close() error {
	estate.h.close()
	return nil
}

// DeviceView is the result of [Estate.Load] for one device: a view, or the
// error of the device.
type DeviceView struct {
	Authority string
	View      *View
	Err       error
}

// Load reads the same objects from every device, some devices at the same time.
// A device that fails has its error in place of its view, and does not stop the
// others. The results are in the order of the names. Each device answers.
func (estate *Estate) Load(ctx context.Context, options LoadOptions) ([]DeviceView, error) {
	return estate.LoadKept(ctx, options, 0)
}

// LoadKept loads the same scope as [Estate.Load]. It allows answers of the
// caches by the rule of [Device.LoadKept].
func (estate *Estate) LoadKept(ctx context.Context, options LoadOptions, maxAge time.Duration) ([]DeviceView, error) {
	age, err := milliseconds(maxAge)
	if err != nil {
		return nil, err
	}
	ptr, ok := estate.h.use()
	if !ok {
		return nil, closedError("estate")
	}
	args := &memory{}
	settings := loadSettings(args, options)
	found, err := wait(ctx, []*handle{estate.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			settings.call = call
			return C.bigip_estate_load_kept((*C.bigip_estate)(ptr), settings, age, (**C.bigip_estate_views)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	views := (*C.bigip_estate_views)(found)
	defer C.bigip_estate_views_free(views)
	results := make([]DeviceView, C.bigip_estate_views_count(views))
	for index := range results {
		at := C.size_t(index)
		results[index].Authority = goText(C.bigip_estate_views_authority_at(views, at))
		results[index].Err = lent(C.bigip_estate_views_error_at(views, at))
		if view := C.bigip_estate_views_take(views, at); view != nil {
			results[index].View = newView(view)
		}
	}
	return results, nil
}

// StageStatus reads a journalled stage by ID. An unknown ID gives a not-found error.
func (estate *Estate) StageStatus(ctx context.Context, id string) (*WorkloadStageStatus, error) {
	args := &memory{}
	stage := args.text(id, "stage ID")
	var result *WorkloadStageStatus
	err := estate.runJSON(ctx, args, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_status(ptr, stage, call, out, problem)
		})
	return result, err
}

// Recover continues unfinished stages using the existing estate journal.
func (estate *Estate) Recover(ctx context.Context) ([]WorkloadStageStatus, error) {
	var result []WorkloadStageStatus
	err := estate.runJSON(ctx, &memory{}, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_recover(ptr, call, out, problem)
		})
	return result, err
}

// CloseStage ends a stage that no recovery can finish, such as one
// whose revert stopped because another writer changed the device. The state
// becomes "partial", and other work can change the devices again. It changes no
// value on a device. Call WorkloadStage.Recover first, read each device and
// decide on its values. The journal keeps the actor and the reason. It fails
// with bigip.lock.held while a push of the stage has no known result, or a run
// of a decided stage. A stage without a decision can end while a device does not
// answer: FirstFailure then names that device, and each device that keeps a
// change, with the objects. A stage that is final stays as it is.
func (estate *Estate) CloseStage(ctx context.Context, id, actor, reason string) (*WorkloadStageStatus, error) {
	args := &memory{}
	stage := args.text(id, "stage ID")
	person := args.text(actor, "actor")
	why := args.text(reason, "reason")
	var result *WorkloadStageStatus
	err := estate.runJSON(ctx, args, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_close(ptr, stage, person, why, call, out, problem)
		})
	return result, err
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
	err = estate.runJSON(ctx, args, &result,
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
	err = estate.runJSON(ctx, args, &result,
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
	err := estate.runJSON(ctx, args, &result,
		func(ptr *C.bigip_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_config_sync_status(ptr, request, call, out, problem)
		})
	return result, err
}

func (estate *Estate) runJSON(ctx context.Context, args *memory, result any,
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
