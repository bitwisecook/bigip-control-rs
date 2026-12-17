// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"
)

// REST returns a driver that reads a device through iControl REST. It validates
// the TLS certificate.
func REST(host, username, password string) ReadDriver {
	return ReadDriver{Kind: RESTDriver, Host: host, Username: username, Password: password}
}

// TMSHOverSSH returns a driver that runs tmsh over SSH. The host key must be in
// the known-hosts file.
func TMSHOverSSH(host, username, password, knownHosts string) ReadDriver {
	return ReadDriver{Kind: SSHDriver, Host: host, Username: username, Password: password, KnownHosts: knownHosts}
}

// TMSHOverREST changes a REST driver to run tmsh through iControl REST.
func TMSHOverREST(driver ReadDriver) (ReadDriver, error) {
	if driver.Kind != RESTDriver || driver.Transport != nil {
		return ReadDriver{}, fmt.Errorf("tmsh over HTTPS requires a REST driver without a Transport")
	}
	driver.Tmsh = true
	return driver, nil
}

// Route is a read-only REST route from the catalogue.
type Route struct {
	adaptor    Adaptor
	template   string
	parameters []string
}

// Route returns a route. The parameters replace the template segments, in
// order. The adaptor must use the native REST driver.
func (adaptor Adaptor) Route(template string, parameters ...string) (Route, error) {
	if adaptor.settings().Kind != RESTDriver || adaptor.settings().Tmsh {
		return Route{}, fmt.Errorf("route inspection requires the native REST driver")
	}
	return Route{adaptor: adaptor, template: template, parameters: append([]string(nil), parameters...)}, nil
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
	return route.adaptor.client.RESTRequestTarget(ctx, route.template, route.parameters, query)
}

// RESTRequestTarget returns the encoded path and query for a v21 route
// template. It does not connect to a device.
func (client Client) RESTRequestTarget(ctx context.Context, template string, parameters []string, query url.Values) (string, error) {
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
	native, err := route.adaptor.client.InspectREST(ctx, RESTInspection{
		Driver: route.adaptor.connected(), Method: method, Route: route.template, Parameters: route.parameters, Query: values,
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
