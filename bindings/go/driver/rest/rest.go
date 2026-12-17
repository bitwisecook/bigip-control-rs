// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package rest is the iControl REST driver. A [Route] reads a route of the
// catalogue, and [RESTRequestTarget] encodes the path and the query of one.
package rest

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/seal"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// Route is a read-only REST route from the catalogue.
type Route struct {
	client bigip.Client
	// fmt cannot call ReadDriver.String through a field that is not exported,
	// and would show the password. See seal.Sealed.
	driver     *seal.Sealed[transport.ReadDriver]
	template   string
	parameters []string
}

// NewRoute returns a route on the device of the driver. The parameters replace
// the template segments, in order. The driver must be the native REST driver.
// The route does not use the resolver of the driver.
func NewRoute(client bigip.Client, driver transport.ReadDriver, template string, parameters ...string) (Route, error) {
	if driver.Kind != transport.RESTDriver || driver.Tmsh {
		return Route{}, fmt.Errorf("route inspection requires the native REST driver")
	}
	driver.Secrets = nil
	return Route{client: client, driver: seal.New(driver), template: template,
		parameters: append([]string(nil), parameters...)}, nil
}

// Response is an HTTP reply. Body holds the original bytes. An HTTP error
// status is also a Response.
type Response struct {
	StatusCode int
	Header     http.Header
	Body       []byte
}

// DecodeJSON decodes the body into a pointer.
func (response Response) DecodeJSON(destination any) error {
	return json.Unmarshal(response.Body, destination)
}

// Get reads the route. Each query parameter must have only one value.
func (route Route) Get(ctx context.Context, query url.Values) (Response, error) {
	return route.inspect(ctx, http.MethodGet, query)
}

// Head reads only the headers.
func (route Route) Head(ctx context.Context, query url.Values) (Response, error) {
	return route.inspect(ctx, http.MethodHead, query)
}

// Options reads the methods that the route supports.
func (route Route) Options(ctx context.Context, query url.Values) (Response, error) {
	return route.inspect(ctx, http.MethodOptions, query)
}

// RequestTarget returns the encoded path and query of the route. It does not
// connect to the device.
func (route Route) RequestTarget(ctx context.Context, query url.Values) (string, error) {
	return RESTRequestTarget(ctx, route.client, route.template, route.parameters, query)
}

// RESTRequestTarget returns the encoded path and query for a v21 route
// template. It does not connect to a device.
func RESTRequestTarget(ctx context.Context, client bigip.Client, template string, parameters []string, query url.Values) (string, error) {
	values, err := restQueryValues(query)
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

func restQueryValues(query url.Values) (map[string]string, error) {
	values := make(map[string]string, len(query))
	for name, entries := range query {
		if len(entries) != 1 {
			return nil, fmt.Errorf("expected one value for query parameter %q", name)
		}
		values[name] = entries[0]
	}
	return values, nil
}

func (route Route) inspect(ctx context.Context, method string, query url.Values) (Response, error) {
	values, err := restQueryValues(query)
	if err != nil {
		return Response{}, err
	}
	native, err := InspectREST(ctx, route.client, RESTInspection{
		Driver: route.driver.Get(), Method: method, Route: route.template, Parameters: route.parameters, Query: values,
	})
	if err != nil {
		return Response{}, err
	}
	response := Response{StatusCode: int(native.Status), Header: make(http.Header)}
	for _, pair := range native.Headers {
		response.Header.Add(pair[0], pair[1])
	}
	if native.BodyBytes != nil {
		response.Body = native.BodyBytes
		return response, nil
	}
	switch native.Encoding {
	case "json":
		response.Body = native.Body
	case "text", "base64":
		var body string
		if err := json.Unmarshal(native.Body, &body); err != nil {
			return Response{}, err
		}
		if native.Encoding == "base64" {
			response.Body, err = base64.StdEncoding.DecodeString(body)
		} else {
			response.Body = []byte(body)
		}
	default:
		return Response{}, fmt.Errorf("unknown BIG-IP response encoding %q", native.Encoding)
	}
	return response, err
}

// RESTInspection selects a REST route from the catalogue. Method is GET, HEAD
// or OPTIONS. Parameters replace the template segments, in order.
type RESTInspection struct {
	Driver     transport.ReadDriver `json:"driver"`
	Method     string               `json:"method"`
	Route      string               `json:"route"`
	Parameters []string             `json:"parameters,omitempty"`
	Query      map[string]string    `json:"query,omitempty"`
}

// RESTResponse is the reply of the device. Headers can contain the same name
// more than once. Encoding tells if Body is a JSON value, a UTF-8 string or a
// base64 string. For JSON and text, BodyBytes holds the original bytes.
type RESTResponse struct {
	Status    uint16          `json:"status"`
	Headers   [][2]string     `json:"headers"`
	Encoding  string          `json:"encoding"`
	Body      json.RawMessage `json:"body"`
	BodyBytes []byte          `json:"body_base64,omitempty"`
}

// InspectREST sends one read-only request to a route in the catalogue.
func InspectREST(ctx context.Context, client bigip.Client, input RESTInspection) (RESTResponse, error) {
	var result RESTResponse
	driver := input.Driver
	input.Driver.Transport = nil
	err := transport.Invoke(ctx, client, driver, "rest_inspect", input, &result)
	return result, err
}
