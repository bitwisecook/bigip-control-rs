// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestAnOrderedProfileReadsAndWritesThroughItsFirstDriver(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	_, device := open(t, native.Profiles{
		"east-a": native.Ordered(native.FixtureTmsh(lab), native.Fixture(lab)),
	}, native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)

	// The first driver answers, and gives each field that it reads.
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	observed, ok := view.Get(poolKey)
	if !ok || observed.Source() != "tmsh" {
		t.Fatalf("observation %v from %q", ok, observed.Source())
	}
	fields := observed.Fields()
	if len(fields) == 0 || observed.SourceOf(fields[0].Name) != "tmsh" {
		t.Fatalf("%d fields, the first from %q", len(fields), observed.SourceOf(fields[0].Name))
	}
	if sources := observed.Sources(); len(sources) != 0 {
		t.Fatalf("sources %v", sources)
	}
	for _, difference := range view.Differences() {
		if difference.Source != "tmsh" || len(difference.Others) == 0 {
			t.Fatalf("difference %+v", difference)
		}
		// The object or the part of the key gives the same difference.
		holder := observed
		for _, part := range observed.Parts() {
			if part.Observation.Key() == difference.Key {
				holder = part.Observation
			}
		}
		if others := holder.Differences()[difference.Field]; len(others) != len(difference.Others) {
			t.Fatalf("difference %+v, the observation gives %+v", difference, others)
		}
	}

	// tmsh carries the whole change, so it is one switch and has no groups.
	tx := transaction(t, device, "ordered-1")
	setRatio(t, tx, poolKey, web1, 5)
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if groups := preview.Groups(); len(groups) != 0 {
		t.Fatalf("groups %+v", groups)
	}
	if err := tx.AcceptOrdered(); err != nil {
		t.Fatal(err)
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 5 {
		t.Fatalf("outcome committed %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}
	outcome.AcceptOrdered()

	// A part of an ordered profile is REST or tmsh.
	_, err = native.Open(ctx, native.Profiles{
		"east-a": native.Ordered(native.Fixture(lab), native.Archive("a.scf", nil)),
	}, native.Providers{})
	expectCode(t, err, "bigip.profile.drivers")
}
