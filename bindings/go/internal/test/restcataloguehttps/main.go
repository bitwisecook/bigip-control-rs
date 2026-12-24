// SPDX-License-Identifier: MIT

package main

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strings"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
)

func inspect(driver native.RestDriver, providers native.Providers, fields []string) error {
	probe, method, template := fields[0], fields[1], fields[2]
	query := url.Values{"$select": {"fullPath,generation"}, "name": {"a & b"}, "probe": {probe}}
	response, err := driver.Inspect(context.Background(), providers,
		rest.RESTInspection{Method: method, Route: template, Parameters: fields[3:], Query: query})
	if err != nil {
		return err
	}
	status, body := http.StatusOK, []byte{' ', 0, 255, '\n'}
	if method == http.MethodHead {
		status, body = http.StatusForbidden, nil
	}
	if response.StatusCode != status || !bytes.Equal(response.Body, body) ||
		!slices.Equal(response.Header.Values("X-Fixture"), []string{"first", "second"}) {
		return fmt.Errorf("unexpected response: HTTP %d", response.StatusCode)
	}
	return nil
}

func main() {
	connection, err := native.HTTPS(net.JoinHostPort("127.0.0.1", os.Getenv("BIGIP_REST_FIXTURE_PORT")), "reader",
		native.TLSOptions{InsecureSkipVerify: true})
	if err != nil {
		log.Fatal(err)
	}
	defer connection.Close()
	driver := native.RestDriver{Connection: connection}
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte("fixture"), nil
	}}

	input := bufio.NewScanner(os.Stdin)
	output := bufio.NewWriter(os.Stdout)
	for input.Scan() {
		fields := strings.Split(input.Text(), "\t")
		if len(fields) < 3 {
			log.Fatal("incomplete fixture row")
		}
		if err := inspect(driver, providers, fields); err != nil {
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
