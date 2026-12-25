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
	"runtime"
	"unsafe"
)

// AS3Workload plans the deployment of one tenant of an AS3 declaration in JSON.
// AS3 owns the full partition of the tenant, and deletes each object that is
// there and not in the declaration. A document has a token in place of each
// secret, such as {"secret": "probe", "version": "1"}. Call
// [Transaction.Compare] before the preview or the commit. No I/O.
func (device *Device) AS3Workload(declaration []byte, tenant, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		document := args.text(string(declaration), "AS3 declaration")
		name := args.text(tenant, "tenant")
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_as3_workload(ptr, document, name, ownerText, id, made, problem)
	})
}

// AS3Retirement plans the removal of an AS3 tenant with each object in its
// partition. No I/O.
func (device *Device) AS3Retirement(tenant, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		name := args.text(tenant, "tenant")
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_as3_retirement(ptr, name, ownerText, id, made, problem)
	})
}

// FastApplication is an application that FAST rendered. [Device.FastRender]
// gives it.
type FastApplication struct {
	h                      *handle
	template, tenant, name string
	declaration            string
}

// Close frees the application. A transaction that was made from it continues.
func (application *FastApplication) Close() error {
	application.h.close()
	return nil
}

// Template returns the name of the template, such as examples/simple_tcp.
func (application *FastApplication) Template() string { return application.template }

// Tenant returns the tenant, which is also the partition.
func (application *FastApplication) Tenant() string { return application.tenant }

// Name returns the name of the application in the tenant.
func (application *FastApplication) Name() string { return application.name }

// Declaration returns the AS3 declaration with only this application, as JSON
// with a token for each secret.
func (application *FastApplication) Declaration() []byte { return []byte(application.declaration) }

// FastRender renders a template of FAST on the device. The request is JSON with
// name and parameters. FAST makes no application, and gets a marker in place of
// each secret.
func (device *Device) FastRender(ctx context.Context, request []byte) (*FastApplication, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	document := args.text(string(request), "FAST request")
	found, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_fast_render((*C.bigip_device)(ptr), document, call, (**C.bigip_fast_application)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	rendered := (*C.bigip_fast_application)(found)
	application := &FastApplication{
		h:           newHandle(found, func(p unsafe.Pointer) { C.bigip_fast_application_free((*C.bigip_fast_application)(p)) }),
		template:    goText(C.bigip_fast_application_template(rendered)),
		tenant:      goText(C.bigip_fast_application_tenant(rendered)),
		name:        goText(C.bigip_fast_application_name(rendered)),
		declaration: goText(C.bigip_fast_application_declaration(rendered)),
	}
	runtime.SetFinalizer(application, (*FastApplication).Close)
	return application, nil
}

// FastWorkload plans the deployment of an application that FAST rendered. AS3
// deploys it with the other applications of the tenant, as the device has them.
// No I/O.
func (device *Device) FastWorkload(application *FastApplication, owner, requestID string) (*Transaction, error) {
	rendered, ok := application.h.use()
	if !ok {
		return nil, closedError("application")
	}
	defer application.h.done()
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_fast_workload(ptr, (*C.bigip_fast_application)(rendered), ownerText, id, made, problem)
	})
}

// FastRetirement plans the removal of one application of FAST. The others of
// the tenant stay. The last one goes with [Device.AS3Retirement]. No I/O.
func (device *Device) FastRetirement(tenant, application, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		tenantText := args.text(tenant, "tenant")
		name := args.text(application, "application")
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_fast_retirement(ptr, tenantText, name, ownerText, id, made, problem)
	})
}

// Compare compares each AS3 tenant with the device, and reads the baselines as
// [Transaction.Load] does. AS3 makes and removes objects of its own for a
// comparison, and a protected input goes to the device. So the account needs
// permission to change it.
func (tx *Transaction) Compare(ctx context.Context) error {
	_, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, _ *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_compare(ptr, call, problem)
	})
	return err
}

// TenantReviews returns what the last [Transaction.Compare] found for each AS3
// tenant. No I/O.
func (tx *Transaction) TenantReviews() ([]TenantReview, error) {
	ptr, err := tx.open()
	if err != nil {
		return nil, err
	}
	defer tx.h.done()
	var reviews *C.bigip_tenant_reviews
	var problem *C.bigip_error
	if C.bigip_transaction_tenant_reviews((*C.bigip_transaction)(ptr), &reviews, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_tenant_reviews_free(reviews)
	found := make([]TenantReview, C.bigip_tenant_reviews_count(reviews))
	for index := range found {
		one := C.bigip_tenant_reviews_at(reviews, C.size_t(index))
		found[index] = TenantReview{
			Tenant: goText(one.tenant), Version: goText(one.version), LockKey: goText(one.lock_key),
			Changes: tenantChanges(one.changes, one.change_count), Drift: tenantChanges(one.drift, one.drift_count),
		}
	}
	return found, nil
}

func tenantChanges(changes *C.bigip_tenant_change, count C.size_t) []TenantChange {
	found := make([]TenantChange, 0, count)
	for _, one := range unsafe.Slice(changes, count) {
		change := TenantChange{
			Effect: TenantEffect(goText(one.effect)), Kind: goText(one.kind), Path: goText(one.path),
			OnlySecrets: bool(one.only_secrets),
		}
		for _, property := range unsafe.Slice(one.properties, one.property_count) {
			change.Properties = append(change.Properties, goText(property))
		}
		found = append(found, change)
	}
	return found
}

// TemporaryFiles returns the temporary files that the AS3 deployment of the run
// made. It is empty while the run has no result. It reads only the journal.
func (run *Run) TemporaryFiles(ctx context.Context) ([]TemporaryFile, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_temporary_files(ptr, call, (**C.bigip_temporary_files)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	lent := (*C.bigip_temporary_files)(found)
	defer C.bigip_temporary_files_free(lent)
	files := make([]TemporaryFile, C.bigip_temporary_files_count(lent))
	for index := range files {
		one := C.bigip_temporary_files_at(lent, C.size_t(index))
		files[index] = TemporaryFile{
			Path: goText(one.path), State: TemporaryFileState(goText(one.state)), Reason: TemporaryFileReason(goText(one.reason)),
		}
	}
	return files, nil
}
