// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func display(counter *uint64) string {
	if counter == nil {
		return "-"
	}
	return fmt.Sprint(*counter)
}

func main() {
	if len(os.Args) != 3 {
		log.Fatal("usage: timing RULE STATS.json")
	}
	document, err := os.ReadFile(os.Args[2])
	if err != nil {
		log.Fatal(err)
	}
	timing, err := (bigip.Client{}).ParseRuleTiming(context.Background(), os.Args[1], document)
	if err != nil {
		log.Fatal(err)
	}
	for _, row := range timing.Events {
		fmt.Println(row.Event, display(row.Executions), display(row.MinCycles), display(row.Aborts))
	}
}
