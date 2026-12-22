// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package rest has the raw requests of the iControl REST driver.
// [RESTRequestTarget] encodes the path and the query of a route of the
// catalogue. A native.RestDriver, in the package adaptor/native, sends a
// [RESTInspection].
package rest

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// RESTInspection is a read-only request for a route of the catalogue.
type RESTInspection struct {
	// Method is GET, HEAD or OPTIONS. If it is empty, it is GET.
	Method string
	// Route is the template of the route, such as
	// /mgmt/tm/ltm/pool/{resource-id}.
	Route string
	// Parameters replace the template segments, in order.
	Parameters []string
	// Query has one value for each parameter.
	Query url.Values
}

// MarshalJSON returns the form of the binding protocol. A query parameter with
// no value, or with more than one, is an error.
func (inspection RESTInspection) MarshalJSON() ([]byte, error) {
	query, err := queryValues(inspection.Query)
	if err != nil {
		return nil, err
	}
	method := inspection.Method
	if method == "" {
		method = http.MethodGet
	}
	return json.Marshal(struct {
		Method     string            `json:"method"`
		Route      string            `json:"route"`
		Parameters []string          `json:"parameters,omitempty"`
		Query      map[string]string `json:"query,omitempty"`
	}{method, inspection.Route, inspection.Parameters, query})
}

// Response is an HTTP reply. Body holds the original bytes. An HTTP error
// status is also a Response.
type Response struct {
	StatusCode int
	Header     http.Header
	Body       []byte
}

// UnmarshalJSON reads the form of the binding protocol.
func (response *Response) UnmarshalJSON(data []byte) error {
	var native struct {
		Status    int             `json:"status"`
		Headers   [][2]string     `json:"headers"`
		Encoding  string          `json:"encoding"`
		Body      json.RawMessage `json:"body"`
		BodyBytes []byte          `json:"body_base64"`
	}
	if err := json.Unmarshal(data, &native); err != nil {
		return err
	}
	*response = Response{StatusCode: native.Status, Header: make(http.Header), Body: native.BodyBytes}
	for _, pair := range native.Headers {
		response.Header.Add(pair[0], pair[1])
	}
	if native.BodyBytes != nil {
		return nil
	}
	switch native.Encoding {
	case "json":
		response.Body = native.Body
		return nil
	case "text", "base64":
		var body string
		if err := json.Unmarshal(native.Body, &body); err != nil {
			return err
		}
		if native.Encoding == "text" {
			response.Body = []byte(body)
			return nil
		}
		var err error
		response.Body, err = base64.StdEncoding.DecodeString(body)
		return err
	}
	return fmt.Errorf("unknown BIG-IP response encoding %q", native.Encoding)
}

// DecodeJSON decodes the body into a pointer.
func (response Response) DecodeJSON(destination any) error {
	return json.Unmarshal(response.Body, destination)
}

// RESTRequestTarget returns the encoded path and query for a v21 route
// template. It does not connect to a device.
func RESTRequestTarget(ctx context.Context, client bigip.Client, template string, parameters []string, query url.Values) (string, error) {
	values, err := queryValues(query)
	if err != nil {
		return "", err
	}
	input := struct {
		Route      string            `json:"route"`
		Parameters []string          `json:"parameters,omitempty"`
		Query      map[string]string `json:"query,omitempty"`
	}{template, parameters, values}
	var result string
	err = client.Invoke(ctx, "rest_bind", input, &result)
	return result, err
}

func queryValues(query url.Values) (map[string]string, error) {
	values := make(map[string]string, len(query))
	for name, entries := range query {
		if len(entries) != 1 {
			return nil, fmt.Errorf("expected one value for query parameter %q", name)
		}
		values[name] = entries[0]
	}
	return values, nil
}
