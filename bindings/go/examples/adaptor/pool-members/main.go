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
	withMonitor := len(os.Args) == 3 && os.Args[2] == "--with-monitor"
	if len(os.Args) != 2 && !withMonitor {
		log.Fatal("usage: pool-members QUALIFIED_POOL [--with-monitor]")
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
	pool, err := adaptor.New((bigip.Client{}), "site", driver).Pool(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	ctx := context.Background()
	var members []adaptor.PoolMember
	var policy, revision string
	var monitors []string
	if withMonitor {
		config, err := pool.ReadConfiguration(ctx)
		if err != nil {
			log.Fatal(err)
		}
		members = config.Members
		revision = config.Revision
		monitors = config.MonitorPolicy.Monitors
		policy = config.MonitorPolicy.Mode
		if config.MonitorPolicy.Minimum != 0 {
			policy = fmt.Sprintf("%s:%d", policy, config.MonitorPolicy.Minimum)
		}
	} else {
		members, err = pool.Members(ctx)
		if err != nil {
			log.Fatal(err)
		}
	}
	for _, member := range members {
		if member.Endpoint == nil {
			fmt.Println(member.Name, "-")
			continue
		}
		scope, port := "-", "-"
		if value, ok := member.Endpoint.RouteDomain(); ok {
			scope = fmt.Sprint(value)
		}
		if value, ok := member.Endpoint.Port(); ok {
			port = fmt.Sprint(value)
		}
		fmt.Println(member.Name, member.Endpoint.IP(), scope, port)
	}
	if withMonitor {
		fmt.Println("policy", policy)
		fmt.Println("revision", revision)
		for _, monitor := range monitors {
			fmt.Println("monitor", monitor)
		}
	}
}
