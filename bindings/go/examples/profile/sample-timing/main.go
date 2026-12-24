// SPDX-License-Identifier: MIT

// Command sample-timing shows how much processor time an iRule uses.
//
// The program reads the statistics of one iRule from the device. It changes nothing. Set
// BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./profile/sample-timing /Common/redirect
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// display shows a counter. A nil counter is one that the device did not give, and is not zero.
func display(counter *uint64) string {
	if counter == nil {
		return "-"
	}
	return fmt.Sprint(*counter)
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 2 {
		log.Fatal("usage: sample-timing RULE")
	}
	driver, err := connect.REST()
	if err != nil {
		log.Fatal(err)
	}

	// Give back the token of the login at the end.
	defer native.LogOut()

	// Read the statistics one time. The device counts only while the timing of the iRule is on.
	sample, err := driver.SampleRuleTiming(context.Background(), connect.Providers(), model.ObjectPath(os.Args[1]))
	if err != nil {
		connect.Fatal(err)
	}

	// The sample has the name and the version of the device that gave it.
	fmt.Println(sample.Device.Member, sample.Device.Version, sample.Device.Build)

	// The device can add a warning to its reply. A dash means that it has none.
	warning := "-"
	if sample.Timing.Warning != nil {
		warning = *sample.Timing.Warning
	}
	fmt.Println(warning)

	// An iRule has one row for each event. The cycles are those of the fastest run. An abort is
	// a run that stopped with an error.
	for _, row := range sample.Timing.Events {
		fmt.Println(row.Event, display(row.Executions), display(row.MinCycles), display(row.Aborts))
	}
}
