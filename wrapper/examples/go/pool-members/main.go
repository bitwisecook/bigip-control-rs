// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"
	"strconv"

	bigip "github.com/bitwisecook/bigip-control-rs/wrapper/go"
)

func main() {
	if len(os.Args) != 2 {
		log.Fatal("usage: pool-members QUALIFIED_POOL")
	}
	host := os.Getenv("BIGIP_HOST")
	driver := bigip.REST(host, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD"))
	if setting := os.Getenv("BIGIP_REST_PORT"); setting != "" {
		port, err := strconv.ParseUint(setting, 10, 16)
		if err != nil {
			log.Fatal(err)
		}
		driver.Port = uint16(port)
	}
	verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
	driver.VerifyTLS = &verify
	pool, err := (bigip.Client{}).Adaptor("site", driver).Pool(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	members, err := pool.Members(context.Background())
	if err != nil {
		log.Fatal(err)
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
}
