// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func associationEstate(t *testing.T) (*native.Estate, *native.Device) {
	t.Helper()
	conn := over(t, &answering{before: func(_ *transport.Request) (*transport.Response, error) {
		t.Error("workload association used a device transport")
		return nil, errors.New("unexpected device request")
	}})
	driver := native.RestDriver{Connection: conn}
	adaptor, err := native.Open(context.Background(), native.Drivers{
		"east": {driver}, "west": {driver},
	}, native.Providers{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = adaptor.Close() })
	estate, err := adaptor.Estate()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = estate.Close() })
	device, err := adaptor.Device("east")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = device.Close() })
	return estate, device
}

func TestNativeWorkloadAssociationOwnsBothDirections(t *testing.T) {
	estate, device := associationEstate(t)
	t.Setenv("PATH", "")
	ctx := context.Background()
	pool := native.Key{Kind: "ltm/pool", Name: "/P/pool"}
	member := pool.Part("ltm/pool/members", "/P/m:443")
	id := native.WorkloadID{Provider: "registry", Name: "checkout"}
	billing := native.WorkloadID{Provider: "registry", Name: "billing"}
	east := native.AssociationObject{Authority: "east", Key: member}
	west := native.AssociationObject{Authority: "west", Key: member}
	revision, ambiguity, partial := "rev-2", "same name in two sites", "inventory unavailable"
	resolver := func(_ context.Context, lookup native.AssociationLookup) ([]native.AssociationSource, error) {
		var rows []native.WorkloadAssociation
		if workload, ok := lookup.Workload(); ok {
			if workload != id {
				return nil, errors.New("wrong workload selector")
			}
			rows = []native.WorkloadAssociation{{Workload: id, Object: east}, {Workload: id, Object: west, Ambiguity: &ambiguity}}
		} else {
			object, ok := lookup.Object()
			if !ok || object != west {
				return nil, errors.New("wrong object selector")
			}
			rows = []native.WorkloadAssociation{{Workload: id, Object: west}, {Workload: billing, Object: west}}
		}
		return []native.AssociationSource{
			{Source: "registry", Revision: &revision, Associations: rows},
			{Source: "labels", PartialReason: &partial},
		}, nil
	}
	report, err := estate.WorkloadAssociations(ctx, native.LookupWorkload(id), resolver)
	if err != nil {
		t.Fatal(err)
	}
	lookup, ok := report.Lookup.Workload()
	if !ok || lookup != id || len(report.Sources) != 2 {
		t.Fatalf("wrong forward report: %#v", report)
	}
	if source := report.Sources[0]; source.Source != "registry" || source.Revision == nil ||
		*source.Revision != "rev-2" || source.PartialReason != nil || len(source.Associations) != 2 {
		t.Fatalf("wrong registry source: %#v", source)
	}
	if source := report.Sources[1]; source.Source != "labels" || source.Revision != nil ||
		source.PartialReason == nil || *source.PartialReason != partial || len(source.Associations) != 0 {
		t.Fatalf("wrong partial source: %#v", source)
	}
	if rows := report.Sources[0].Associations; rows[0].Object != east || rows[0].Ambiguity != nil ||
		rows[1].Object != west || rows[1].Ambiguity == nil || *rows[1].Ambiguity != ambiguity {
		t.Fatalf("wrong forward rows: %#v", rows)
	}
	reverse, err := estate.WorkloadAssociations(ctx, native.LookupObject(west), resolver)
	if err != nil {
		t.Fatal(err)
	}
	object, ok := reverse.Lookup.Object()
	if !ok || object != west || len(reverse.Sources) != 2 || len(reverse.Sources[0].Associations) != 2 {
		t.Fatalf("wrong reverse report: %#v", reverse)
	}
	if row := reverse.Sources[0].Associations[1]; row.Workload != billing || row.Object != west || row.Ambiguity != nil {
		t.Fatalf("wrong reverse row: %#v", row)
	}
	revision = "rev-3"
	if *report.Sources[0].Revision != "rev-2" {
		t.Fatal("report borrowed resolver memory")
	}
	claims, err := device.Claims([]native.Key{pool})
	if err != nil || len(claims) != 1 || claims[0] != nil {
		t.Fatalf("lookup changed claims: %#v, %v", claims, err)
	}
}

func TestNativeWorkloadAssociationRefusesBadEvidence(t *testing.T) {
	estate, _ := associationEstate(t)
	ctx := context.Background()
	id := native.WorkloadID{Provider: "registry", Name: "checkout"}
	key := native.Key{Kind: "ltm/pool", Name: "/P/pool"}.Part("ltm/pool/members", "/P/m:443")
	other := native.Key{Kind: "ltm/pool", Name: "/P/other"}.Part("ltm/pool/members", "/P/m:443")
	lookup := native.LookupObject(native.AssociationObject{Authority: "west", Key: key})
	revision := "rev-1"
	report, err := estate.WorkloadAssociations(ctx, lookup, func(context.Context, native.AssociationLookup) ([]native.AssociationSource, error) {
		return []native.AssociationSource{{
			Source: "registry", Revision: &revision,
			Associations: []native.WorkloadAssociation{{Workload: id, Object: native.AssociationObject{Authority: "west", Key: other}}},
		}}, nil
	})
	expectCode(t, err, "bigip.observation.invalid")
	if len(report.Sources) != 0 {
		t.Fatal("wrong parent produced evidence")
	}
	cause := errors.New("registry unavailable")
	_, err = estate.WorkloadAssociations(ctx, lookup, func(context.Context, native.AssociationLookup) ([]native.AssociationSource, error) {
		return nil, cause
	})
	expectCode(t, err, "bigip.observation.invalid")
	if !errors.Is(err, cause) || err.Error() == cause.Error() {
		t.Fatalf("lost typed failure or cause: %v", err)
	}
	_, err = estate.WorkloadAssociations(ctx, lookup, func(context.Context, native.AssociationLookup) ([]native.AssociationSource, error) {
		panic("resolver failure")
	})
	expectCode(t, err, "bigip.observation.invalid")
}

func TestNativeWorkloadAssociationCancellation(t *testing.T) {
	estate, _ := associationEstate(t)
	lookup := native.LookupWorkload(native.WorkloadID{Provider: "registry", Name: "checkout"})
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	called := make(chan struct{}, 1)
	_, err := estate.WorkloadAssociations(ctx, lookup, func(context.Context, native.AssociationLookup) ([]native.AssociationSource, error) {
		called <- struct{}{}
		return nil, nil
	})
	if !errors.Is(err, context.Canceled) || len(called) != 0 {
		t.Fatalf("cancelled lookup dispatched or returned the wrong error: %v", err)
	}

	ctx, cancel = context.WithCancel(context.Background())
	defer cancel()
	started, release, providerDone := make(chan struct{}), make(chan struct{}), make(chan error, 1)
	defer close(release)
	type outcome struct {
		report native.AssociationReport
		err    error
	}
	finished := make(chan outcome, 1)
	go func() {
		report, err := estate.WorkloadAssociations(ctx, lookup, func(providerCtx context.Context, _ native.AssociationLookup) ([]native.AssociationSource, error) {
			close(started)
			<-release
			providerDone <- providerCtx.Err()
			return []native.AssociationSource{{Source: "late evidence"}}, nil
		})
		finished <- outcome{report, err}
	}()
	select {
	case <-started:
	case <-time.After(5 * time.Second):
		t.Fatal("resolver did not start")
	}
	cancel()
	select {
	case result := <-finished:
		var wait *native.WaitError
		if !errors.Is(result.err, context.Canceled) || !errors.As(result.err, &wait) || len(result.report.Sources) != 0 {
			t.Fatalf("cancelled resolver published a report or returned wrong error: %#v", result)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("call waited for cancelled provider")
	}
	// The provider can finish after the C handle has been released.
	t.Cleanup(func() {
		select {
		case err := <-providerDone:
			if !errors.Is(err, context.Canceled) {
				t.Errorf("resolver did not receive cancellation: %v", err)
			}
		case <-time.After(5 * time.Second):
			t.Error("resolver did not settle")
		}
	})
}
