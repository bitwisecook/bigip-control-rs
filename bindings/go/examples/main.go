// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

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
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	var result json.RawMessage
	reply := map[string]any{"version": 1}
	if err := client.Invoke(ctx, req.Operation, req.Input, &result); err != nil {
		var rejection *bigip.APIError
		if !errors.As(err, &rejection) {
			return err
		}
		reply["error"] = map[string]string{"code": rejection.Code, "message": rejection.Message}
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
