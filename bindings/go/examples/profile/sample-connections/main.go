// SPDX-License-Identifier: MIT

// Command sample-connections shows the connections of the virtual servers on one port.
//
// The program reads the connection table of the device one time. It changes nothing. Set
// BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./profile/sample-connections 443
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

// display shows a counter. A nil counter is one that the device did not give, and is not zero.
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

	// Give back the token of the login at the end.
	defer native.LogOut()
	port, err := strconv.ParseUint(os.Args[1], 10, 16)
	if err != nil {
		connect.Fatal(err)
	}

	// Read the table one time. On a device with much traffic, the table can be large.
	sample, err := driver.SampleConnections(context.Background(), connect.Providers(), uint16(port))
	if err != nil {
		connect.Fatal(err)
	}

	// The sample has the name and the version of the device that gave it.
	fmt.Println(sample.Device.Member, sample.Device.Version, sample.Device.Build)

	// The device can add a warning to its reply, for example if it did not show every
	// connection.
	if sample.Table.Warning != nil {
		fmt.Println(*sample.Table.Warning)
	}

	// Show the address of the client and the address of the virtual server.
	for _, row := range sample.Table.Connections {
		domain := "-"
		if row.Client.RouteDomain != nil {
			domain = fmt.Sprint(*row.Client.RouteDomain)
		}
		fmt.Println(row.Client.IP, domain, row.Listener.IP, sample.Table.ListenerPort)

		// The origin is the server behind the BIG-IP. A connection without one has not selected a
		// pool member.
		if row.Origin != nil {
			fmt.Println(row.Origin.IP, row.Origin.Port != nil)
		}

		// The counters start at zero when the connection opens.
		fmt.Println(display(row.ClientLeg.BytesReceived), display(row.OriginLeg.BytesSent),
			display(row.OriginLeg.PacketsReceived))
	}
}
