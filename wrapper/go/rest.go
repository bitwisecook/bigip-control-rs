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

// REST opens the native read-only REST carrier with TLS verification.
func REST(host, username, password string) ReadDriver {
	return ReadDriver{Kind: RESTDriver, Host: host, Username: username, Password: password}
}

// TMSHOverSSH configures the SSH carrier with an explicit known-hosts file.
func TMSHOverSSH(host, username, password, knownHosts string) ReadDriver {
	return ReadDriver{Kind: SSHDriver, Host: host, Username: username, Password: password, KnownHosts: knownHosts}
}

// TMSHOverREST selects the managed tmsh carrier on a REST connection.
func TMSHOverREST(driver ReadDriver) (ReadDriver, error) {
	if driver.Kind != RESTDriver {
		return ReadDriver{}, fmt.Errorf("tmsh over HTTPS requires a REST driver")
	}
	driver.Tmsh = true
	return driver, nil
}

// Route is a read-only catalogue route bound to its adaptor.
type Route struct {
	adaptor    Adaptor
	template   string
	parameters []string
}

// Route binds ordered path parameters. Only the native REST carrier can inspect routes.
func (adaptor Adaptor) Route(template string, parameters ...string) (Route, error) {
	if adaptor.driver.Kind != RESTDriver || adaptor.driver.Tmsh {
		return Route{}, fmt.Errorf("route inspection requires the native REST driver")
	}
	return Route{adaptor: adaptor, template: template, parameters: append([]string(nil), parameters...)}, nil
}

// Response contains HTTP status, repeated headers and the original body bytes.
type Response struct {
	StatusCode int
	Header     http.Header
	Body       []byte
}

// DecodeJSON decodes the response body into a destination pointer.
func (response Response) DecodeJSON(destination any) error {
	return json.Unmarshal(response.Body, destination)
}

// Get reads the bound route with optional query arguments.
func (route Route) Get(ctx context.Context, query url.Values) (Response, error) {
	return route.inspect(ctx, http.MethodGet, query)
}

// Head reads headers from the bound route.
func (route Route) Head(ctx context.Context, query url.Values) (Response, error) {
	return route.inspect(ctx, http.MethodHead, query)
}

// Options reads the advertised methods for the bound route.
func (route Route) Options(ctx context.Context, query url.Values) (Response, error) {
	return route.inspect(ctx, http.MethodOptions, query)
}

// RequestTarget previews the encoded target for this bound route.
func (route Route) RequestTarget(ctx context.Context, query url.Values) (string, error) {
	return route.adaptor.client.RESTRequestTarget(ctx, route.template, route.parameters, query)
}

// RESTRequestTarget binds a v21 template to an encoded target without a connection.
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
		Driver: route.adaptor.driver, Method: method, Route: route.template, Parameters: route.parameters, Query: values,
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
