// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command bigip-layers sends requests from files to the library, and shows each reply.
//
// The program does not connect to a device. Each file has one request in JSON, with the
// members operation and input.
//
//	go run . request.json
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func replay(client bigip.Client, filename string, output io.Writer) error {
	// Read one request. The input stays as raw JSON, because its form depends on the operation.
	data, err := os.ReadFile(filename)
	if err != nil {
		return err
	}
	var req struct {
		Operation string          `json:"operation"`
		Input     json.RawMessage `json:"input"`
	}
	if err := json.Unmarshal(data, &req); err != nil {
		return err
	}

	// Stop the operation if it takes more than 30 seconds.
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	// Send the request. The client starts the bridge program, which has the library in it.
	var result json.RawMessage
	reply := map[string]any{"version": 1}
	if err := client.Invoke(ctx, req.Operation, req.Input, &result); err != nil {
		// The library refused the request. This is a normal reply, thus show its error record.
		// Another error means that the bridge did not run, and the program stops.
		var rejection *bigip.APIError
		if !errors.As(err, &rejection) {
			return err
		}
		reply["error"] = rejection.Record
	} else {
		reply["result"] = result
	}
	return json.NewEncoder(output).Encode(reply)
}

func main() {
	for _, filename := range os.Args[1:] {
		if err := replay(bigip.Client{}, filename, os.Stdout); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
	}
}
