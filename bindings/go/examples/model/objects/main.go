// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// This example reads linked objects, then plans some renames. It does not
// change the device.
package main

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"sort"
	"strconv"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

var options = adaptor.LoadOptions{
	Follow: []string{"default-pool.members.node", "default-pool.monitor", "rules"},
	Whole:  true,
}

func driver() (transport.ReadDriver, error) {
	if len(os.Args) == 2 {
		return transport.Archive(os.Args[1], transport.SCF), nil
	}
	host := os.Getenv("BIGIP_HOST")
	driver := transport.REST(host, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD"))
	if setting := os.Getenv("BIGIP_REST_PORT"); setting != "" {
		port, err := strconv.ParseUint(setting, 10, 16)
		if err != nil {
			return driver, err
		}
		driver.Port = uint16(port)
	}
	verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
	driver.VerifyTLS = &verify
	return driver, nil
}

// named returns the name of the target, or the reason why the link does not
// lead to one.
func named(name string, err error) string {
	var link *model.LinkError
	if !errors.As(err, &link) {
		return name
	}
	reason := map[error]string{
		model.ErrNotConfigured: "not_configured",
		model.ErrNotFound:      "not_found",
		model.ErrNotLoaded:     "not_loaded",
	}
	return fmt.Sprintf("%s (%s)", cmp.Or(link.Target, "none"), reason[link.Reason])
}

func show(view *model.View) error {
	for _, vs := range view.LtmVirtuals() {
		state := "off"
		if vs.Enabled() {
			state = "on"
		}
		fmt.Println("virtual", vs.Name(), vs.Destination(), state)
		pool, err := vs.DefaultPool()
		fmt.Println("  pool", named(pool.Name(), err))
		rules, err := vs.Rules()
		if err != nil {
			return err
		}
		for _, rule := range rules {
			fmt.Println("  rule", rule.Name())
		}
	}
	for _, pool := range view.LtmPools() {
		fmt.Println("pool", pool.Name(), pool.LoadBalancingMode())
		if pool.IsSet("description") {
			fmt.Println("  description", pool.Description())
		}
		for _, member := range pool.Members() {
			fmt.Println("  member", member.Name(), member.Destination(), member.Ratio(), member.PriorityGroup())
			node, err := member.Node()
			fmt.Println("    node", named(node.Name(), err))
		}
		for _, monitor := range pool.MonitorLinks() {
			fmt.Println("  monitor", named(monitor.Target, monitor.Err))
		}
		for _, use := range pool.UsedBy() {
			field := use.Field
			if use.InText {
				field = "in text"
			}
			if use.InCode {
				field = "in code, by " + use.Field
			}
			fmt.Println("  used by", use.Object, field)
		}
		if !pool.UsersKnown() {
			fmt.Println("  used by things that were not read, perhaps")
		}
	}
	return nil
}

func refusals(ctx context.Context, view *model.View, name string) error {
	pool, err := view.LtmPool(name)
	if err != nil {
		return err
	}
	draft := view.Draft()
	draft.Delete(pool)
	var refused *model.RefusedError
	if err := draft.Check(ctx); !errors.As(err, &refused) {
		return fmt.Errorf("%s: %w", name, err)
	}
	for _, refusal := range refused.Refusals {
		fmt.Printf("refused %s %s", refusal.Reason, refusal.Object)
		for _, user := range refusal.Users {
			fmt.Printf(", %s", user.Object)
		}
		fmt.Println()
	}
	return nil
}

func change(ctx context.Context, view *model.View, remove bool) (*model.ChangePlan, error) {
	vs, err1 := view.LtmVirtual("/Shop/checkout")
	spare, err2 := view.LtmVirtual("/Shop/checkout_v6")
	blue, err3 := vs.DefaultPool()
	green, err4 := view.LtmPool("/Shop/green")
	images, err5 := view.LtmPool("/Shop/images")
	web1, err6 := view.LtmNode("/Common/web1")
	v6, err7 := view.LtmNode("/Shop/v6")
	web2, err8 := blue.Member("/Common/web2:8443")
	if err := errors.Join(err1, err2, err3, err4, err5, err6, err7, err8); err != nil {
		return nil, err
	}
	draft := view.Draft()
	draft.Rename(blue, "/Shop/blue-old")
	draft.Rename(green, "/Shop/green-live")
	draft.Rename(web1, "/Common/web1-a")
	vs.Edit(draft).SetDefaultPool(green).SetDescription("Moved to green")
	spare.Edit(draft).SetDefaultPool(blue).SetEnabled(true)
	web2.Edit(draft).SetRatio(5)
	blue.Edit(draft).ClearDescription()
	draft.AddLtmPool("/Shop/canary").AddMember(v6, 8443).SetRatio(1)
	rename := model.PlanOptions{Move: []string{"ltm node"}}
	if !remove {
		// Without a move, the plan makes a copy and deletes the original. A
		// device cannot prove that the original is unused, thus the plan must
		// move the pools.
		rename.Move = append(rename.Move, "ltm pool")
	}
	var blocked *model.BlockedError
	if _, err := draft.Preview(ctx, rename); errors.As(err, &blocked) {
		fmt.Print("blocked ", blocked.Reason)
		for _, object := range blocked.Objects {
			fmt.Print(" ", object)
		}
		fmt.Println()
	}
	// This call says that a person examined the iRule, and that it does not use
	// the old name of the pool.
	rule, err := view.Get(model.ObjectRef{Kind: "ltm rule", Name: "/Shop/route"})
	if err != nil {
		return nil, err
	}
	draft.Reviewed(rule)
	if remove {
		draft.Delete(images)
		// This call says that a person examined the policy, and that it does
		// not use this pool.
		policy, err := view.Get(model.ObjectRef{Kind: "ltm policy", Name: "/Shop/paths"})
		if err != nil {
			return nil, err
		}
		draft.Reviewed(policy)
	}
	return draft.Preview(ctx, rename)
}

func report(plan *model.ChangePlan) {
	for _, item := range plan.Review {
		fmt.Printf("review %s: %s becomes %s\n", item.User, item.Old, item.New)
	}
	for _, step := range plan.Steps {
		fmt.Print(step.Action, " ", step.Object)
		if step.CopyOf != nil {
			fmt.Print(" from ", *step.CopyOf)
		}
		if step.To != nil {
			fmt.Print(" to ", *step.To)
		}
		fmt.Println()
		fields := make([]string, 0, len(step.Settings))
		for field := range step.Settings {
			fields = append(fields, field)
		}
		sort.Strings(fields)
		for _, field := range fields {
			setting := step.Settings[field]
			switch {
			case len(setting.Links) > 0:
				fmt.Print("  set ", field)
				for i, link := range setting.Links {
					if i > 0 {
						fmt.Print(",")
					}
					fmt.Print(" ", link)
				}
				fmt.Println()
			case setting.Value != nil:
				fmt.Println("  set", field, setting.Value)
			default:
				fmt.Println("  clear", field)
			}
		}
	}
}

func run(ctx context.Context) error {
	if len(os.Args) > 2 {
		return errors.New("usage: objects [CONFIGURATION], or set BIGIP_HOST")
	}
	source, err := driver()
	if err != nil {
		return err
	}
	device := adaptor.New(bigip.Client{}, "site", source)
	view, err := device.Load(ctx, "ltm/virtual", options)
	if err != nil {
		return err
	}
	if err := show(view); err != nil {
		return err
	}
	for _, name := range []string{"/Shop/blue", "/Shop/images"} {
		if err := refusals(ctx, view, name); err != nil {
			return err
		}
	}
	again, err := device.Load(ctx, "ltm/virtual", options)
	if err != nil {
		return err
	}
	other, err := again.LtmPool("/Shop/blue")
	if err != nil {
		return err
	}
	draft := view.Draft()
	draft.Delete(other)
	if errors.Is(draft.Check(ctx), model.ErrOtherView) {
		fmt.Println("refused an object from another view")
	}
	// A device never proves that a pool is unused, thus the example deletes a
	// pool only if it reads text.
	plan, err := change(ctx, view, len(os.Args) == 2)
	if err != nil {
		return err
	}
	report(plan)
	return nil
}

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}
