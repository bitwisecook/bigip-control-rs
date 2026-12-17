// SPDX-License-Identifier: MIT

package main

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"log"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strconv"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func inspect(site adaptor.Adaptor, fields []string) error {
	probe, method, template := fields[0], fields[1], fields[2]
	route, err := site.Route(template, fields[3:]...)
	if err != nil {
		return err
	}
	query := url.Values{"$select": {"fullPath,generation"}, "name": {"a & b"}, "probe": {probe}}
	ctx := context.Background()
	var response rest.Response
	status, body := http.StatusOK, []byte{' ', 0, 255, '\n'}
	switch method {
	case http.MethodGet:
		response, err = route.Get(ctx, query)
	case http.MethodHead:
		response, err = route.Head(ctx, query)
		status, body = http.StatusForbidden, nil
	case http.MethodOptions:
		response, err = route.Options(ctx, query)
	default:
		return fmt.Errorf("unknown fixture method %q", method)
	}

	if err != nil {
		return err
	}
	if response.StatusCode != status || !bytes.Equal(response.Body, body) ||
		!slices.Equal(response.Header.Values("X-Fixture"), []string{"first", "second"}) {
		return fmt.Errorf("unexpected response: HTTP %d", response.StatusCode)
	}
	return nil
}

func main() {
	port, err := strconv.ParseUint(os.Getenv("BIGIP_REST_FIXTURE_PORT"), 10, 16)
	if err != nil || port == 0 {
		log.Fatal("invalid fixture port")
	}
	driver := transport.REST("127.0.0.1", "reader", "fixture")
	verify := false
	driver.Port, driver.VerifyTLS = uint16(port), &verify
	site := adaptor.New(bigip.Client{}, "fixture", driver)

	input := bufio.NewScanner(os.Stdin)
	output := bufio.NewWriter(os.Stdout)
	for input.Scan() {
		fields := strings.Split(input.Text(), "\t")
		if len(fields) < 3 {
			log.Fatal("incomplete fixture row")
		}
		if err := inspect(site, fields); err != nil {
			log.Fatalf("%s %s: %v", fields[1], fields[2], err)
		}
		fmt.Fprintln(output, fields[0])
	}
	if err := input.Err(); err != nil {
		log.Fatal(err)
	}
	if err := output.Flush(); err != nil {
		log.Fatal(err)
	}
}
