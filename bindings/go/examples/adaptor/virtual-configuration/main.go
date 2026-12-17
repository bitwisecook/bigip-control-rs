// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"flag"
	"fmt"
	"log"
	"os"
	"strconv"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func main() {
	tmsh := flag.Bool("tmsh", false, "read through tmsh over HTTPS")
	flag.Parse()
	if flag.NArg() != 1 {
		log.Fatal("usage: virtual-configuration [-tmsh] QUALIFIED_VIRTUAL")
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
	if *tmsh {
		connection, err := transport.TMSHOverREST(driver)
		if err != nil {
			log.Fatal(err)
		}
		driver = connection
	}
	virtual, err := adaptor.New((bigip.Client{}), "site", driver).VirtualServer(flag.Arg(0))
	if err != nil {
		log.Fatal(err)
	}
	readback, err := virtual.ReadConfiguration(context.Background())
	if err != nil {
		log.Fatal(err)
	}
	endpoint := readback.Destination
	address := endpoint.Hostname()
	if ip := endpoint.IP(); ip.IsValid() {
		address = ip.String()
	}
	domain, port := "-", "-"
	if id, ok := endpoint.RouteDomain(); ok {
		domain = fmt.Sprint(id)
	}
	if number, ok := endpoint.Port(); ok {
		port = fmt.Sprint(number)
	}
	fmt.Println(address, domain, port, readback.Revision)
	pool := "-"
	if readback.Pool != nil {
		pool = string(readback.Pool.Path())
	}
	fmt.Println("pool", pool)
	for _, rule := range readback.Rules {
		fmt.Println("rule", rule.Path())
	}
}
