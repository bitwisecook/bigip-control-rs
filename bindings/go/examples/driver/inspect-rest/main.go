// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command inspect-rest sends one read-only request to a route of iControl REST.
//
// The program shows the reply as the device wrote it. It changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./driver/inspect-rest GET /mgmt/tm/ltm/pool -- '$select=name'
package main

import (
	"context"
	"fmt"
	"log"
	"net/url"
	"os"
	"slices"
	"strings"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
)

func main() {
	log.SetFlags(0)
	arguments := os.Args[1:]

	// Only these three methods are safe, because they change nothing on the device.
	if len(arguments) < 2 || !slices.Contains([]string{"GET", "HEAD", "OPTIONS"}, arguments[0]) {
		log.Fatal("usage: inspect-rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]")
	}

	// The route is a template of the catalogue. Each key fills one place in it.
	inspection := rest.RESTInspection{Method: arguments[0], Route: arguments[1], Parameters: arguments[2:], Query: url.Values{}}

	// The arguments after -- are the query of the request, for example $select=name.
	if end := slices.Index(inspection.Parameters, "--"); end >= 0 {
		for _, argument := range inspection.Parameters[end+1:] {
			name, value, ok := strings.Cut(argument, "=")
			if !ok || name == "" {
				log.Fatal("supply each query argument as NAME=VALUE")
			}
			inspection.Query.Add(name, value)
		}
		inspection.Parameters = inspection.Parameters[:end]
	}

	// Give back the token of the login at the end. A device has a limit on the number of tokens.
	driver, err := connect.REST()
	if err != nil {
		log.Fatal(err)
	}
	defer native.LogOut()

	// Send the request. The library refuses a route that the catalogue does not have.
	response, err := driver.Inspect(context.Background(), connect.Providers(), inspection)
	if err != nil {
		connect.Fatal(err)
	}

	// Show the status, the headers and the body. A status such as 404 is a reply, and not an
	// error of the program.
	fmt.Println("HTTP", response.StatusCode)
	for name, values := range response.Header {
		for _, value := range values {
			fmt.Printf("%s: %s\n", strings.ToLower(name), value)
		}
	}
	fmt.Println()
	if _, err := os.Stdout.Write(response.Body); err != nil {
		connect.Fatal(err)
	}
}
