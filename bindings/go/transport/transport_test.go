// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package transport

import "testing"

func TestTransportBaseURL(t *testing.T) {
	for want, driver := range map[string]ReadDriver{
		"https://bigip.example":      {Host: "bigip.example"},
		"https://bigip.example:8443": {Host: "bigip.example", Port: 8443},
		"https://[2001:db8::1]":      {Host: "2001:db8::1"},
		"https://[2001:db8::1]:8443": {Host: "[2001:db8::1]", Port: 8443},
		"https://192.0.2.1:443":      {Host: "192.0.2.1", Port: 443},
	} {
		if got := driver.baseURL(); got != want {
			t.Errorf("got %s, want %s", got, want)
		}
	}
}
