// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"
	"strconv"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func display(counter *uint64) string {
	if counter == nil {
		return "-"
	}
	return fmt.Sprint(*counter)
}

func main() {
	if len(os.Args) != 2 {
		log.Fatal("usage: sample-timing RULE")
	}
	host := os.Getenv("BIGIP_HOST")
	driver := transport.REST(host, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD"))
	if setting := os.Getenv("BIGIP_REST_PORT"); setting != "" {
		port, err := strconv.ParseUint(setting, 10, 16)
		if err != nil {
			log.Fatal(err)
		}
		driver.Port = uint16(port)
	}
	verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
	driver.VerifyTLS = &verify
	rule, err := adaptor.New((bigip.Client{}), "site", driver).Rule(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	sample, err := rule.SampleTiming(context.Background())
	if err != nil {
		log.Fatal(err)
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
