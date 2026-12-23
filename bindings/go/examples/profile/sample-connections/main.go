// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"
	"strconv"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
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
		log.Fatal("usage: sample-connections LISTENER_PORT")
	}
	driver, err := connect.REST()
	if err != nil {
		log.Fatal(err)
	}
	defer native.LogOut()
	port, err := strconv.ParseUint(os.Args[1], 10, 16)
	if err != nil {
		connect.Fatal(err)
	}
	sample, err := driver.SampleConnections(context.Background(), connect.Providers(), uint16(port))
	if err != nil {
		connect.Fatal(err)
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
