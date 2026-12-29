// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"cmp"
	"context"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func as3Fixture(t *testing.T, name string) []byte {
	t.Helper()
	fixtures := cmp.Or(os.Getenv("BIGIP_FIXTURES"), "../../../../fixtures")
	text, err := os.ReadFile(filepath.Join(fixtures, "as3-deployment", name))
	if err != nil {
		t.Fatal(err)
	}
	return text
}

func as3Device(t *testing.T) *native.Device {
	t.Helper()
	return deviceOfReplies(t, as3Fixture(t, "replies.tsv"))
}

// deviceOfReplies answers from lines with the method, the path, the status and
// the body.
func deviceOfReplies(t *testing.T, lines []byte) *native.Device {
	t.Helper()
	replies := map[string]*transport.Response{}
	for line := range strings.Lines(string(lines)) {
		part := strings.SplitN(strings.TrimSpace(line), "\t", 4)
		status, err := strconv.Atoi(part[2])
		if err != nil {
			t.Fatal(err)
		}
		replies[part[0]+" "+part[1]] = &transport.Response{Status: status, Body: []byte(part[3])}
	}
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		path, _, _ := strings.Cut(request.Target, "?")
		reply, ok := replies[request.Method+" "+path]
		if !ok {
			t.Errorf("unexpected request %s %s", request.Method, request.Target)
			return &transport.Response{Status: 404}, nil
		}
		return reply, nil
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, true))}}, native.Providers{})
	return device
}

func TestAnAS3ComparisonShowsTheObjects(t *testing.T) {
	ctx, device := context.Background(), as3Device(t)
	application, err := device.FastRender(ctx, as3Fixture(t, "render.json"))
	if err != nil {
		t.Fatal(err)
	}
	if application.Template() != "own/pool" || application.Tenant() != "Shop" || application.Name() != "A1" ||
		!strings.Contains(string(application.Declaration()), `"web"`) {
		t.Fatalf("unexpected application: %+v", application)
	}
	for operation, plan := range map[string]func() (*native.Transaction, error){
		"deploy@3.56.0-10": func() (*native.Transaction, error) {
			return device.AS3Workload(as3Fixture(t, "declaration.json"), "Shop", "payments", "")
		},
		"deploy-application@3.56.0-10": func() (*native.Transaction, error) {
			return device.FastWorkload(application, "payments", "")
		},
	} {
		change, err := plan()
		if err != nil {
			t.Fatal(err)
		}
		defer change.Close()
		if reviews, err := change.TenantReviews(); err != nil || len(reviews) != 0 {
			t.Fatalf("reviews before the comparison: %v, %v", reviews, err)
		}
		if err := change.Compare(ctx); err != nil {
			t.Fatal(err)
		}
		reviews, err := change.TenantReviews()
		if err != nil || len(reviews) != 1 || len(reviews[0].Changes) != 1 {
			t.Fatalf("unexpected reviews: %+v, %v", reviews, err)
		}
		review, made := reviews[0], reviews[0].Changes[0]
		if review.Tenant != "Shop" || review.Version != "3.56.0-10" || review.LockKey != "" || len(review.Drift) != 0 {
			t.Errorf("unexpected review: %+v", review)
		}
		if made.Effect != native.TenantCreate || made.Key().String() != "ltm/pool /Shop/A1/web" ||
			len(made.Properties) != 0 || made.OnlySecrets {
			t.Errorf("unexpected change: %+v", made)
		}
		_, err = change.Qualify(ctx)
		if problem := expectCode(t, err, "bigip.qualify.capability"); !strings.Contains(problem.Message, operation) {
			t.Errorf("the refusal does not name %s: %v", operation, err)
		}
	}
}

func TestAWrongAS3InputIsRefused(t *testing.T) {
	device := as3Device(t)
	_, err := device.AS3Workload([]byte(`{"a": hidden}`), "Shop", "payments", "")
	if problem := expectCode(t, err, "bigip.c.argument"); strings.Contains(problem.Message, "hidden") {
		t.Errorf("the error shows the document: %v", err)
	}
	_, err = device.AS3Retirement("Common", "payments", "")
	expectCode(t, err, "bigip.preview.path")
	_, err = device.FastRetirement("Shop", "a/b", "payments", "")
	expectCode(t, err, "bigip.preview.path")
	_, err = device.FastRender(context.Background(), []byte(`{"name": "own"}`))
	expectCode(t, err, "bigip.fast.invalid")
	change, err := device.AS3Retirement("Shop", "payments", "retire")
	if err != nil {
		t.Fatal(err)
	}
	defer change.Close()
	if change.RequestID() != "retire" {
		t.Errorf("request ID %q", change.RequestID())
	}
}
