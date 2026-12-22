// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command archive reads a virtual server with its pool, monitors and iRules from
// an archive.
package main

import (
	"context"
	"fmt"
	"log"
	"os"
	"slices"
	"strings"

	"example.org/bigip-layers/connect"
	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func must[T any](result T, err error) T {
	if err != nil {
		log.Fatal(err)
	}
	return result
}

func text(object *native.Observation, field string) string {
	return must(connect.Value(object, field)).String()
}

// answers shows the mode of a wide IP or a DNS pool, and the names of its pools
// or members.
func answers(object *native.Observation, mode string) {
	fmt.Print(object.Key().Kind, " ", text(object, mode))
	for _, part := range object.Parts() {
		fmt.Print(" ", part.Observation.Key().Name)
	}
	fmt.Println()
}

func main() {
	log.SetFlags(0)
	if len(os.Args) < 3 {
		log.Fatal("usage: archive scf|ucs|qkview PATH [FOLDER]")
	}
	folder := "/Tenant/App"
	if len(os.Args) > 3 {
		folder = os.Args[3]
	}
	ctx := context.Background()
	driver := native.ArchiveDriver{Connection: must(native.File(os.Args[2]))}.
		WithOptions(native.ArchiveOptions{Format: os.Args[1]})
	view := must(connect.Load(ctx, driver, native.LoadOptions{
		Kind: "ltm/virtual", Follow: []string{"default-pool.monitor", "rules"},
	}))
	virtual := must(connect.Get(view, native.Key{Kind: "ltm/virtual", Name: folder + "/checkout"}))
	fmt.Println(text(virtual, "destination"))
	pool := must(connect.Get(view, native.Key{Kind: "ltm/pool", Name: text(virtual, "default-pool")}))
	fmt.Println(pool.Key().Name)
	for _, name := range must(connect.Value(virtual, "rules")).Items() {
		rule := must(connect.Get(view, native.Key{Kind: "ltm/rule", Name: name.String()}))
		fmt.Println(rule.Key().Name)
		fmt.Println(text(rule, "code"))
	}
	for _, member := range pool.Parts() {
		fmt.Println(member.Name, text(member.Observation, "node"))
	}

	policy := must(model.ParseMonitorPolicy(ctx, bigip.Client{}, text(pool, "monitor")))
	fmt.Println(policy.Mode)
	for _, monitor := range view.Observations() {
		// A monitor name does not tell its kind.
		kind, ok := strings.CutPrefix(monitor.Key().Kind, "ltm/monitor/")
		if ok && slices.Contains(policy.Monitors, monitor.Key().Name) {
			fmt.Println(kind, text(monitor, "interval"), text(monitor, "timeout"))
		}
	}

	wideIP := native.Key{Kind: "gtm/wideip/a", Name: folder + "/checkout.example.test"}
	answers(must(connect.Object(ctx, driver, wideIP)), "pool-lb-mode")
	for _, object := range must(connect.Load(ctx, driver, native.LoadOptions{Kind: "gtm/pool/a"})).Observations() {
		if object.Key().Kind == "gtm/pool/a" {
			answers(object, "load-balancing-mode")
		}
	}

	// A QKView can leave data out. Then the field is unread.
	omitted := must(connect.Get(view, native.Key{Kind: "ltm/virtual", Name: folder + "/without-rules"}))
	if rules, ok := omitted.Field("rules"); ok && rules.State == native.Unset {
		fmt.Println("no rules")
	} else {
		fmt.Println("rules are unread")
	}
}
