// SPDX-License-Identifier: MIT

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
	defer native.LogOut()
	sample, err := driver.SampleRuleTiming(context.Background(), connect.Providers(), model.ObjectPath(os.Args[1]))
	if err != nil {
		connect.Fatal(err)
	}
	fmt.Println(sample.Device.Member, sample.Device.Version, sample.Device.Build)
	warning := "-"
	if sample.Timing.Warning != nil {
		warning = *sample.Timing.Warning
	}
	fmt.Println(warning)
	for _, row := range sample.Timing.Events {
		fmt.Println(row.Event, display(row.Executions), display(row.MinCycles), display(row.Aborts))
	}
}
