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

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// CredentialsFunc gives the password of an account on an authority. The
// library overwrites the slice after the login, so give a copy that it can
// clear. An error, or an empty password, fails the login with the class
// unauthenticated and the code bigip.credentials.failed.
type CredentialsFunc func(ctx context.Context, authority, account string) ([]byte, error)

// Providers are the journal, the resolver of secrets and the credentials
// function of an adaptor.
type Providers struct {
	// Journal is the folder of a durable journal. If it is empty, the journal is
	// in memory and ends with the process.
	Journal string
	// Secrets gets the value of a secret. The driver calls it just before the
	// send. secret.SecretResolverFunc makes one from a function.
	Secrets secret.SecretResolver
	// Credentials gives the password of an account at each login, so a
	// rotation needs no new connection. It runs in a goroutine of its own.
	// Open gives it to each connection. If another open adaptor uses the
	// connection with its own function, Open fails with the code
	// bigip.credentials.shared. A login without a function fails with the code
	// bigip.credentials.none.
	Credentials CredentialsFunc
}

// install gives the resolver and the credentials function to the providers of
// the library.
func (providers Providers) install(held *C.bigip_providers) error {
	if providers.Secrets != nil {
		resolver, err := newResolver(providers.Secrets)
		if err != nil {
			return err
		}
		set := C.bigip_providers_set_secrets(held, resolver)
		C.bigip_secret_resolver_free(resolver)
		if !set {
			return &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the providers refused the resolver"}
		}
	}
	if providers.Credentials != nil {
		if err := setCredentials(held, providers.Credentials); err != nil {
			return err
		}
	}
	return nil
}

// Adaptor is an open adaptor: the devices of its drivers, and the runs of its
// journal.
type Adaptor struct{ h *handle }

// OpenDrivers opens an adaptor with one driver per authority. Use [NewListDriver]
// to select an ordered set of leaf or cached drivers. The adaptor retains its
// drivers and their connections.
func OpenDrivers(ctx context.Context, drivers map[string]Driver, providers Providers) (*Adaptor, error) {
	entries := make(Drivers, len(drivers))
	for authority, driver := range drivers {
		entries[authority] = []Driver{driver}
	}
	return Open(ctx, entries, providers)
}

// Open opens an adaptor from the original authority map. Multiple entries for
// one authority form an ordered list. New callers can use [OpenDrivers].
func Open(ctx context.Context, drivers Drivers, providers Providers) (*Adaptor, error) {
	if err := checkABI(); err != nil {
		return nil, err
	}
	table, err := drivers.table()
	if err != nil {
		return nil, err
	}
	defer C.bigip_drivers_free(table)
	var args memory
	defer args.release()
	var held *C.bigip_providers
	var problem *C.bigip_error
	if providers.Journal != "" {
		folder := args.text(providers.Journal, "journal")
		if args.err != nil {
			return nil, args.err
		}
		if C.bigip_providers_journal(folder, &held, &problem) != C.BIGIP_SUCCEEDED {
			return nil, failure(problem)
		}
	} else {
		held = C.bigip_providers_in_memory()
	}
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return nil, err
	}
	found, err := wait(ctx, nil, &memory{}, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_adaptor_open(table, held, call, (**C.bigip_adaptor)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	opened := &Adaptor{newHandle(found, func(p unsafe.Pointer) { C.bigip_adaptor_free((*C.bigip_adaptor)(p)) })}
	runtime.SetFinalizer(opened, func(forgotten *Adaptor) { forgotten.h.close() })
	return opened, nil
}

// Close frees the adaptor, and gives the tokens of its iControl REST logins
// back to the devices. It waits for them for about 2 seconds at most. A device,
// a transaction or a run that it gave stays usable, and logs in again.
func (adaptor *Adaptor) Close() error {
	adaptor.h.close()
	C.bigip_logout_wait()
	return nil
}

// Device returns the device of an authority. It does no I/O.
func (adaptor *Adaptor) Device(authority string) (*Device, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	defer adaptor.h.done()
	var args memory
	defer args.release()
	name := args.text(authority, "authority")
	if args.err != nil {
		return nil, args.err
	}
	var device *C.bigip_device
	var problem *C.bigip_error
	if C.bigip_adaptor_device((*C.bigip_adaptor)(ptr), name, &device, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	opened := &Device{
		h:         newHandle(unsafe.Pointer(device), func(p unsafe.Pointer) { C.bigip_device_free((*C.bigip_device)(p)) }),
		authority: goText(C.bigip_device_authority(device)),
	}
	runtime.SetFinalizer(opened, (*Device).Close)
	return opened, nil
}

// Run finds a run by its ID, from this or another process.
func (adaptor *Adaptor) Run(ctx context.Context, id string) (*Run, error) {
	return adaptor.findRun(ctx, id, "run ID", func(ptr *C.bigip_adaptor, text *C.char, call *C.bigip_call, out **C.bigip_run, problem **C.bigip_error) C.bigip_result {
		return C.bigip_adaptor_run(ptr, text, call, out, problem)
	})
}

// RunForRequest finds the admitted run for an earlier request ID in this
// adaptor's journal. Use the same durable journal when reopening it in
// another process. Use [Adaptor.Run] if you already have the run ID.
func (adaptor *Adaptor) RunForRequest(ctx context.Context, id string) (*Run, error) {
	return adaptor.findRun(ctx, id, "request ID", func(ptr *C.bigip_adaptor, text *C.char, call *C.bigip_call, out **C.bigip_run, problem **C.bigip_error) C.bigip_result {
		return C.bigip_adaptor_run_for_request(ptr, text, call, out, problem)
	})
}

func (adaptor *Adaptor) findRun(ctx context.Context, id, subject string,
	lookup func(*C.bigip_adaptor, *C.char, *C.bigip_call, **C.bigip_run, **C.bigip_error) C.bigip_result,
) (*Run, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	args := &memory{}
	text := args.text(id, subject)
	found, err := wait(ctx, []*handle{adaptor.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return lookup((*C.bigip_adaptor)(ptr), text, call, (**C.bigip_run)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	return newRun((*C.bigip_run)(found)), nil
}

// Recover continues each run of the journal that has no final outcome, and
// returns their statuses.
func (adaptor *Adaptor) Recover(ctx context.Context) ([]RunStatus, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	found, err := wait(ctx, []*handle{adaptor.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_adaptor_recover((*C.bigip_adaptor)(ptr), call, (**C.bigip_run_statuses)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	list := (*C.bigip_run_statuses)(found)
	defer C.bigip_run_statuses_free(list)
	statuses := make([]RunStatus, C.bigip_run_statuses_count(list))
	for index := range statuses {
		statuses[index] = runStatus(C.bigip_run_statuses_at(list, C.size_t(index)))
	}
	return statuses, nil
}
