// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"errors"
	"os"
	"reflect"
	"strconv"
	"strings"
	"testing"
	"time"
)

// TestTmshChange sends the requests of bindings/tests/test_tmsh_change.py, in
// their order.
func TestTmshChange(t *testing.T) {
	port, err := strconv.ParseUint(os.Getenv("BIGIP_REST_PORT"), 10, 16)
	if err != nil || os.Getenv("BIGIP_TMSH_CHANGE_TEST") == "" {
		t.Skip("requires bindings/tests/test_tmsh_change.py")
	}
	driver := REST("127.0.0.1", "reader", "fixture")
	verify := false
	driver.Port, driver.VerifyTLS = uint16(port), &verify
	adaptor := (Client{}).Adaptor("fixture", driver)
	writer := adaptor.TmshWriter()
	writer.Limit = 90 * time.Second
	ctx := context.Background()

	checkTmshReads(t, ctx, adaptor)
	checkTmshChanges(t, ctx, writer)

	refused := func(delivery TmshDelivery, text string, err error) {
		t.Helper()
		var failure *TmshError
		if !errors.As(err, &failure) || failure.Delivery != delivery || !strings.Contains(err.Error(), text) ||
			strings.Contains(err.Error(), "hunter2") {
			t.Errorf("expected %s with %q, got %v", delivery, text, err)
		}
	}
	run := func(command TmshCommand) error {
		_, err := writer.Run(ctx, command)
		return err
	}
	refused(TmshAnswered, "01020036:3", run(TmshCommand{Verb: TmshSave, Component: "sys config"}))
	refused(TmshMaybeDelivered, "not known", run(TmshCommand{Verb: TmshRun, Component: "util ping"}))
	refused(TmshNotSent, "more than one object", run(TmshCommand{Verb: TmshDelete, Component: "ltm pool", Name: "all"}))
	refused(TmshNotSent, "no commands", writer.Transaction(ctx, TmshApply))
	refused(TmshNotSent, "only create, modify and delete", writer.Transaction(ctx, TmshApply, TmshCommand{Verb: TmshReboot}))

	password := TmshCommand{Verb: TmshModify, Component: "ltm monitor http", Name: "p",
		Arguments: TmshArguments{TmshWord("password"), SecretToken{Secret: "probe"}}}
	var missing *SecretError
	if err := run(password); !errors.As(err, &missing) || missing.Reason != SecretNoResolver {
		t.Errorf("a command used a secret without a resolver: %v", err)
	}
	driver.Secrets = SecretResolverFunc(func(context.Context, SecretLookup) ([]byte, error) {
		return []byte("sentinel-hunter2"), nil
	})
	writer = (Client{}).Adaptor("fixture", driver).TmshWriter()
	refused(TmshNotSent, "Use SSH", run(password))

	ended, cancel := context.WithCancel(ctx)
	cancel()
	_, err = writer.Run(ended, TmshCommand{Verb: TmshReboot})
	refused(TmshNotSent, "canceled", err)
}

func checkTmshReads(t *testing.T, ctx context.Context, adaptor Adaptor) {
	t.Helper()
	checkPool := func(output TmshOutput, err error) {
		t.Helper()
		settings := []TmshSetting{{"load-balancing-mode", "round-robin"}, {"members", "none"}}
		if err != nil || len(output.Entries) != 1 || output.Entries[0].Name != "/Common/web" ||
			output.Entries[0].Header != "ltm pool web" || !reflect.DeepEqual(output.Entries[0].Settings, settings) ||
			!reflect.DeepEqual(output.Warnings, []string{"ltm/pool is deprecated"}) ||
			!reflect.DeepEqual(output.Options, []string{"all-properties"}) {
			t.Fatalf("unexpected pool: %+v, %v", output, err)
		}
	}
	pool := TmshQuery{Component: "ltm pool", Name: "/Common/web"}
	checkPool(adaptor.Tmsh(ctx, pool))
	for _, query := range []TmshQuery{
		{Action: TmshShow, Component: "ltm pool", Pattern: "/Common/w*", Arguments: TmshWords("members")},
		{Component: "ltm pool", Folder: "/Common", WithoutDefaults: true},
	} {
		if _, err := adaptor.Tmsh(ctx, query); err != nil {
			t.Fatal(err)
		}
	}
	help, err := adaptor.Tmsh(ctx, TmshQuery{Action: TmshHelp, Component: "ltm pool"})
	if err != nil || help.Entries != nil || help.Text != "done" {
		t.Fatalf("unexpected manual page: %+v, %v", help, err)
	}
	for text, query := range map[string]TmshQuery{
		"01020036:3":           {Component: "sys nothing", Name: "a"},
		"more than one object": {Component: "ltm pool", Name: "all"},
	} {
		if _, err := adaptor.Tmsh(ctx, query); err == nil || !strings.Contains(err.Error(), text) {
			t.Errorf("expected %q, got %v", text, err)
		}
	}
	checkPool(adaptor.Tmsh(ctx, pool))
}

func checkTmshChanges(t *testing.T, ctx context.Context, writer TmshWriter) {
	t.Helper()
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	for _, verb := range []TmshVerb{TmshCopy, TmshCreate, TmshDelete, TmshGenerate, TmshInstall, TmshLoad, TmshModify,
		TmshMove, TmshPublish, TmshResetStats, TmshRestart, TmshRevoke, TmshRun, TmshSave, TmshSendMail, TmshStart,
		TmshStop, TmshUninstall} {
		output, err := writer.Run(ctx, TmshCommand{Verb: verb, Component: "ltm pool", Name: "a"})
		must(err)
		if output != "done" {
			t.Errorf("output of %s: %q", verb, output)
		}
	}
	members := TmshCommand{Verb: TmshModify, Component: "ltm pool", Name: "/Common/web", Arguments: append(
		TmshWords("members", "add"),
		TmshArguments{TmshWord("192.0.2.1:80"), TmshWords("description", "two words")})}
	for _, command := range []TmshCommand{
		{Verb: TmshReboot},
		{Verb: TmshShutdown},
		{Verb: TmshSaveToFile, Query: &TmshQuery{Action: TmshShow, Component: "sys connection"}, File: "connections"},
		{Verb: TmshDelete, Component: "ltm pool", Pattern: "/Common/w*"},
		members,
	} {
		_, err := writer.Run(ctx, command)
		must(err)
	}
	must(writer.Transaction(ctx, TmshValidate, members))
	must(writer.Transaction(ctx, TmshApply, members))
	stanza := "ltm data-group internal /Common/a {\n    type string\n}\n"
	must(writer.Merge(ctx, TmshApply, stanza))
	must(writer.Merge(ctx, TmshValidate, stanza))
	for _, addition := range []string{"", "# edited\n"} {
		changed, err := writer.Edit(ctx, TmshApply, "ltm pool", "/Common/web",
			func(text string) (string, error) { return text + addition, nil })
		must(err)
		if changed != (addition != "") {
			t.Errorf("an edit that adds %q returned %t", addition, changed)
		}
	}
}

func TestTmshWithoutBridge(t *testing.T) {
	writer := Client{Executable: "does-not-exist"}.Adaptor("east", REST("192.0.2.1", "a", "b")).TmshWriter()
	_, err := writer.Run(context.Background(), TmshCommand{Verb: TmshReboot})
	var failure *TmshError
	if !errors.As(err, &failure) || failure.Delivery != TmshNotSent {
		t.Errorf("expected a change that was not sent, got %v", err)
	}
}
