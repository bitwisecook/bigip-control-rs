// SPDX-License-Identifier: MIT

// Command checked-change loads, previews, commits and reverts one change on an in-memory fixture.
package main

import (
	"context"
	"fmt"
	"log"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func change(ctx context.Context) error {
	const poolName = "/P/checkout"
	const first = "/P/web1:8443"
	const second = "/P/web2:8443"
	// Make a pool with two members. The device is only in memory.
	fixture, err := native.NewFixturePool(poolName, []native.FixtureMember{
		{Name: first, Ratio: 2}, {Name: second, Ratio: 1},
	})
	if err != nil {
		return err
	}
	defer fixture.Close()

	connection, err := native.Fixture(fixture)
	if err != nil {
		return err
	}
	defer connection.Close()
	// Open an adaptor with one device, and name the pool to change.
	adaptor, err := native.Open(ctx, native.Drivers{
		"east-a": {native.RestDriver{Connection: connection}},
	}, native.Providers{})
	if err != nil {
		return err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("east-a")
	if err != nil {
		return err
	}
	defer device.Close()

	pool, err := device.Key("ltm/pool", poolName)
	if err != nil {
		return err
	}
	// The request ID gives the change a name. A later process can find the run with it.
	tx, err := device.Transaction("checkout-member-ratio")
	if err != nil {
		return err
	}
	defer tx.Close()
	// Put the new ratio of the first member in the draft. This sends nothing.
	if err := tx.Set(pool, []string{"members", first, "ratio"}, native.Integer(5)); err != nil {
		return err
	}
	// Read the present state of the pool, and compare the draft with it.
	if err := tx.Load(ctx); err != nil {
		return err
	}
	preview, err := tx.Preview()
	if err != nil {
		return err
	}
	if !preview.Ready() || len(preview.Changes()) != 1 {
		return fmt.Errorf("expected one ready change")
	}
	// A preview starts no run, and the device keeps the old ratio.
	if run, admitted := tx.Run(); admitted {
		run.Close()
		return fmt.Errorf("preview admitted a run")
	}
	if value, ok := fixture.Ratio(poolName, first); !ok || value != 2 {
		return fmt.Errorf("preview changed the member")
	}
	fmt.Println("preview: ratio 2 -> 5")

	// Commit the change. The device now has the new ratio.
	outcome, err := tx.Commit(ctx)
	if err != nil {
		return err
	}
	defer outcome.Close()
	if value, ok := fixture.Ratio(poolName, first); !outcome.Committed() || !ok || value != 5 {
		return fmt.Errorf("commit did not produce ratio 5")
	}
	// The run records what occurred. Its state comes from the journal.
	run, admitted := tx.Run()
	if !admitted {
		return fmt.Errorf("commit did not admit a run")
	}
	defer run.Close()
	recorded, err := run.Status(ctx)
	if err != nil {
		return err
	}
	if recorded.State != "committed" {
		return fmt.Errorf("unexpected run state %s", recorded.State)
	}
	fmt.Println("commit: ratio 5, run committed")

	// Revert the change. This is a new run, and it does not change the other member.
	inverse, err := outcome.Revert(ctx)
	if err != nil {
		return err
	}
	defer inverse.Close()
	value, ok := fixture.Ratio(poolName, first)
	neighbour, neighbourFound := fixture.Ratio(poolName, second)
	if !inverse.Committed() || !ok || value != 2 || !neighbourFound || neighbour != 1 {
		return fmt.Errorf("revert did not restore the expected ratios")
	}
	fmt.Println("revert: ratio 2, neighbour ratio 1")
	return nil
}

func main() {
	log.SetFlags(0)
	if err := change(context.Background()); err != nil {
		log.Fatal(err)
	}
}
