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
		log.Fatal("usage: sample-connections LISTENER_PORT")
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
	port, err := strconv.ParseUint(os.Args[1], 10, 16)
	if err != nil {
		log.Fatal(err)
	}
	sample, err := adaptor.New((bigip.Client{}), "site", driver).SampleConnections(context.Background(), uint16(port))
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(sample.Device.Member, sample.Device.Version, sample.Device.Build)
	if sample.Table.Warning != nil {
		fmt.Println(*sample.Table.Warning)
	}
	for _, row := range sample.Table.Connections {
		domain := "-"
		if row.Client.RouteDomain != nil {
			domain = fmt.Sprint(*row.Client.RouteDomain)
		}
		fmt.Println(row.Client.IP, domain, row.Listener.IP, sample.Table.ListenerPort)
		if row.Origin != nil {
			fmt.Println(row.Origin.IP, row.Origin.Port != nil)
		}
		fmt.Println(display(row.ClientLeg.BytesReceived), display(row.OriginLeg.BytesSent),
			display(row.OriginLeg.PacketsReceived))
	}
}
