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

func main() {
	if len(os.Args) != 2 {
		log.Fatal("usage: monitor-timing QUALIFIED_TCP_MONITOR")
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
	monitor, err := adaptor.New((bigip.Client{}), "site", driver).Monitor(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	timing, err := monitor.ReadTiming(context.Background())
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(timing.Interval, timing.Timeout, timing.Revision)
}
