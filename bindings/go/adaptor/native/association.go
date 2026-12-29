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
	"errors"
	"runtime/cgo"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// WorkloadID identifies a workload in the namespace of its provider.
type WorkloadID struct {
	Provider string
	Name     string
}

// AssociationObject identifies an estate object or part on one authority.
type AssociationObject struct {
	Authority string
	Key       Key
}

// AssociationLookup selects one workload or one object. Use [LookupWorkload]
// or [LookupObject] to construct it.
type AssociationLookup struct {
	workload *WorkloadID
	object   *AssociationObject
}

// LookupWorkload selects the objects associated with id.
func LookupWorkload(id WorkloadID) AssociationLookup { return AssociationLookup{workload: &id} }

// LookupObject selects the workloads associated with object.
func LookupObject(object AssociationObject) AssociationLookup {
	return AssociationLookup{object: &object}
}

// Workload returns the selected workload, if any.
func (lookup AssociationLookup) Workload() (WorkloadID, bool) {
	if lookup.workload == nil {
		return WorkloadID{}, false
	}
	return *lookup.workload, true
}

// Object returns the selected object, if any.
func (lookup AssociationLookup) Object() (AssociationObject, bool) {
	if lookup.object == nil {
		return AssociationObject{}, false
	}
	return *lookup.object, true
}

// WorkloadAssociation is a relationship from one source. A nil ambiguity
// denotes a definite match, even if the source also reports other matches.
type WorkloadAssociation struct {
	Workload  WorkloadID
	Object    AssociationObject
	Ambiguity *string
}

// AssociationSource contains the relationships observed at one source and
// revision. A nil partial reason indicates complete coverage. A nil revision
// is valid only for a partial source with no rows.
type AssociationSource struct {
	Source        string
	Revision      *string
	PartialReason *string
	Associations  []WorkloadAssociation
}

// AssociationReport owns the original selector and its attributed evidence.
// A report never grants ownership of its objects.
type AssociationReport struct {
	Lookup  AssociationLookup
	Sources []AssociationSource
}

// AssociationResolver obtains evidence for an exact lookup. It receives
// owned Go values on a goroutine and should honour ctx to stop its own I/O.
type AssociationResolver func(ctx context.Context, lookup AssociationLookup) ([]AssociationSource, error)

// WorkloadAssociations reads and verifies the relationships from resolver.
// Cancellation stops the wait and prevents a late response from being published.
func (estate *Estate) WorkloadAssociations(ctx context.Context, lookup AssociationLookup,
	resolver AssociationResolver,
) (AssociationReport, error) {
	if resolver == nil {
		return AssociationReport{}, argumentError("workload association requires a resolver")
	}
	ptr, ok := estate.h.use()
	if !ok {
		return AssociationReport{}, closedError("estate")
	}
	args := &memory{}
	input := (*C.bigip_association_lookup)(args.alloc(C.sizeof_bigip_association_lookup))
	switch {
	case lookup.workload != nil:
		input.by = C.BIGIP_ASSOCIATION_BY_WORKLOAD
		input.workload = associationWorkload(args, *lookup.workload)
	case lookup.object != nil:
		input.by = C.BIGIP_ASSOCIATION_BY_OBJECT
		input.object = associationObject(args, *lookup.object)
	default:
		args.fail("workload association requires a selector")
	}

	registration := &associationRegistration{ctx: ctx, resolver: resolver}
	held := cgo.NewHandle(registration)
	defer held.Delete()

	handle, err := wait(ctx, []*handle{estate.h}, args, func(call *C.bigip_call, out *unsafe.Pointer,
		problem **C.bigip_error,
	) C.bigip_result {
		registration.call = call
		return C.bigip_go_workload_associations((*C.bigip_estate)(ptr), input, C.uintptr_t(held),
			call, (**C.bigip_association_report)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		var problem *bigip.Error
		if registration.err != nil && errors.As(err, &problem) && problem.Code == "bigip.observation.invalid" {
			err = &callbackError{native: err, cause: registration.err}
		}
		return AssociationReport{}, err
	}
	report := (*C.bigip_association_report)(handle)
	defer C.bigip_association_report_free(report)
	return copyAssociationReport(report)
}

type associationRegistration struct {
	ctx      context.Context
	resolver AssociationResolver
	call     *C.bigip_call
	err      error
}

func (r *associationRegistration) active(answer *C.bigip_association_answer) bool {
	if r.ctx.Err() != nil {
		C.bigip_call_cancel(r.call)
		return false
	}
	return bool(C.bigip_association_answer_active(answer))
}

//export bigipGoWorkloadAssociations
func bigipGoWorkloadAssociations(held C.uintptr_t, input *C.bigip_association_lookup,
	answer *C.bigip_association_answer,
) C.bool {
	r := cgo.Handle(held).Value().(*associationRegistration)
	if !r.active(answer) {
		return false
	}
	lookup, ok := copyAssociationLookup(*input)
	if !ok {
		return false
	}
	ctx, resolver := r.ctx, r.resolver
	pending := startCallback(func() ([]AssociationSource, error) {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		return resolver(ctx, lookup)
	})
	select {
	case <-ctx.Done():
		r.active(answer)
		return false
	case result := <-pending:
		if !r.active(answer) || !result.ok {
			return false
		}
		if result.err != nil {
			r.err = result.err
			return false
		}
		for _, source := range result.result {
			if !r.active(answer) || !r.add(answer, source) {
				return false
			}
		}
		return true
	}
}

func (r *associationRegistration) add(answer *C.bigip_association_answer, source AssociationSource) bool {
	var args memory
	defer args.release()
	evidence := (*C.bigip_association_evidence)(args.alloc(C.sizeof_bigip_association_evidence))
	*evidence = C.bigip_association_evidence{
		source:         args.text(source.Source, "association source"),
		revision:       associationText(&args, source.Revision, "association revision"),
		partial_reason: associationText(&args, source.PartialReason, "partial coverage reason"),
	}
	var rows *C.bigip_workload_association
	if n := len(source.Associations); n > 0 {
		rows = (*C.bigip_workload_association)(args.alloc(uintptr(n) * C.sizeof_bigip_workload_association))
		target := unsafe.Slice(rows, n)
		for index, row := range source.Associations {
			if !r.active(answer) {
				return false
			}
			target[index] = C.bigip_workload_association{
				workload:  associationWorkload(&args, row.Workload),
				object:    associationObject(&args, row.Object),
				ambiguity: associationText(&args, row.Ambiguity, "association ambiguity"),
			}
		}
	}
	if args.err != nil {
		r.err = args.err
		return false
	}
	return bool(C.bigip_association_answer_add(answer, evidence, rows, C.size_t(len(source.Associations))))
}

func associationWorkload(args *memory, id WorkloadID) C.bigip_workload_id {
	return C.bigip_workload_id{
		provider: args.text(id.Provider, "workload provider"), name: args.text(id.Name, "workload name"),
	}
}

func associationObject(args *memory, object AssociationObject) C.bigip_association_object {
	return C.bigip_association_object{authority: args.text(object.Authority, "object authority"), key: cKey(args, object.Key)}
}

func associationText(args *memory, value *string, field string) *C.char {
	if value == nil {
		return nil
	}
	return args.text(*value, field)
}

func copyAssociationText(value *C.char) *string {
	if value == nil {
		return nil
	}
	text := goText(value)
	return &text
}

func copyWorkloadID(id C.bigip_workload_id) WorkloadID {
	return WorkloadID{Provider: goText(id.provider), Name: goText(id.name)}
}

func copyAssociationObject(object C.bigip_association_object) AssociationObject {
	return AssociationObject{Authority: goText(object.authority), Key: goKey(object.key)}
}

func copyAssociationLookup(input C.bigip_association_lookup) (AssociationLookup, bool) {
	switch input.by {
	case C.BIGIP_ASSOCIATION_BY_WORKLOAD:
		return LookupWorkload(copyWorkloadID(input.workload)), true
	case C.BIGIP_ASSOCIATION_BY_OBJECT:
		return LookupObject(copyAssociationObject(input.object)), true
	default:
		return AssociationLookup{}, false
	}
}

func copyAssociationReport(report *C.bigip_association_report) (AssociationReport, error) {
	badReport := &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid workload association report"}
	var input C.bigip_association_lookup
	if !C.bigip_association_report_lookup(report, &input) {
		return AssociationReport{}, badReport
	}
	lookup, ok := copyAssociationLookup(input)
	if !ok {
		return AssociationReport{}, badReport
	}
	result := AssociationReport{Lookup: lookup, Sources: make([]AssociationSource, C.bigip_association_report_count(report))}
	for index := range result.Sources {
		source := C.size_t(index)
		var evidence C.bigip_association_evidence
		var count C.size_t
		if !C.bigip_association_report_source_at(report, source, &evidence, &count) {
			return AssociationReport{}, badReport
		}
		rows := make([]WorkloadAssociation, count)
		for i := range rows {
			var row C.bigip_workload_association
			if !C.bigip_association_report_association_at(report, source, C.size_t(i), &row) {
				return AssociationReport{}, badReport
			}
			rows[i] = WorkloadAssociation{
				Workload: copyWorkloadID(row.workload), Object: copyAssociationObject(row.object),
				Ambiguity: copyAssociationText(row.ambiguity),
			}
		}
		result.Sources[index] = AssociationSource{
			Source: goText(evidence.source), Revision: copyAssociationText(evidence.revision),
			PartialReason: copyAssociationText(evidence.partial_reason), Associations: rows,
		}
	}
	return result, nil
}
