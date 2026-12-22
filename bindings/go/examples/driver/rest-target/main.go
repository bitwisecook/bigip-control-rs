// SPDX-License-Identifier: MIT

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
	pool := "/Common/app/pool"
	if len(os.Args) > 1 {
		pool = os.Args[1]
	}
	target, err := rest.RESTRequestTarget(context.Background(), (bigip.Client{}),
		"/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
		[]string{pool, "/Common/2001:db8::1%7.443"},
		url.Values{"name": {"a & b"}, "$select": {"fullPath,generation"}})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(target)
}
