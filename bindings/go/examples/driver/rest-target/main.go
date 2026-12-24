// SPDX-License-Identifier: MIT

// Command rest-target shows the target of an iControl REST request.
//
// The program makes only the text of the request. It does not connect to a device.
//
//	go run ./driver/rest-target /Common/app/pool
package main

import (
	"context"
	"fmt"
	"log"
	"net/url"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
)

func main() {
	log.SetFlags(0)

	// The pool is in the folder app of the partition Common.
	pool := "/Common/app/pool"
	if len(os.Args) > 1 {
		pool = os.Args[1]
	}

	// Fill the template of the catalogue. The library changes each / of a name to ~, and encodes
	// the % of a route domain. Thus the names stay whole in the target.
	target, err := rest.RESTRequestTarget(context.Background(), (bigip.Client{}),
		"/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
		[]string{pool, "/Common/2001:db8::1%7.443"},
		url.Values{"name": {"a & b"}, "$select": {"fullPath,generation"}})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(target)
}
