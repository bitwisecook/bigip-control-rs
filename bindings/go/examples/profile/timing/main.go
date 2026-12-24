// SPDX-License-Identifier: MIT

// Command timing shows how much processor time an iRule uses, from a saved reply.
//
// The program reads a file with the statistics of iControl REST. It does not connect to a
// device.
//
//	go run ./profile/timing /Common/redirect STATS.json
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// display shows a counter. A nil counter is one that the file does not have, and is not zero.
func display(counter *uint64) string {
	if counter == nil {
		return "-"
	}
	return fmt.Sprint(*counter)
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: timing RULE STATS.json")
	}

	// The file is the reply to a GET of /mgmt/tm/ltm/rule/~Common~redirect/stats.
	document, err := os.ReadFile(os.Args[2])
	if err != nil {
		log.Fatal(err)
	}

	// Find the rows of this iRule in the reply. A reply for another iRule gives an error.
	timing, err := profile.ParseRuleTiming(context.Background(), (bigip.Client{}), os.Args[1], document)
	if err != nil {
		log.Fatal(err)
	}

	// An iRule has one row for each event. The cycles are those of the fastest run. An abort is
	// a run that stopped with an error.
	for _, row := range timing.Events {
		fmt.Println(row.Event, display(row.Executions), display(row.MinCycles), display(row.Aborts))
	}
}
