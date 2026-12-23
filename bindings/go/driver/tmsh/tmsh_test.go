// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package tmsh_test

import (
	"context"
	"errors"
	"net"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// TestTmshChange sends the requests of bindings/tests/test_tmsh_change.py, in
// their order.
func TestTmshChange(t *testing.T) {
	port := os.Getenv("BIGIP_REST_PORT")
	if port == "" || os.Getenv("BIGIP_TMSH_CHANGE_TEST") == "" {
		t.Skip("requires bindings/tests/test_tmsh_change.py")
	}
	https, err := native.HTTPS(net.JoinHostPort("127.0.0.1", port), "reader", native.TLSOptions{InsecureSkipVerify: true})
	if err != nil {
		t.Fatal(err)
	}
	defer https.Close()
	shell, err := native.ShellOverREST(https)
	if err != nil {
		t.Fatal(err)
	}
	defer shell.Close()
	driver := native.TmshDriver{Connection: shell}
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte("fixture"), nil
	}}
	writer := driver.Writer(providers)
	writer.Limit = 90 * time.Second
	ctx := context.Background()

	checkTmshReads(t, ctx, driver, providers)
	checkTmshChanges(t, ctx, writer)

	refused := func(delivery tmsh.TmshDelivery, text string, err error) {
		t.Helper()
		var failure *tmsh.TmshError
		if !errors.As(err, &failure) || failure.Delivery != delivery || !strings.Contains(err.Error(), text) ||
			strings.Contains(err.Error(), "hunter2") {
			t.Errorf("expected %s with %q, got %v", delivery, text, err)
		}
	}
	run := func(command tmsh.TmshCommand) error {
		_, err := writer.Run(ctx, command)
		return err
	}
	refused(tmsh.TmshAnswered, "01020036:3", run(tmsh.TmshCommand{Verb: tmsh.TmshSave, Component: "sys config"}))
	refused(tmsh.TmshMaybeDelivered, "not known", run(tmsh.TmshCommand{Verb: tmsh.TmshRun, Component: "util ping"}))
	refused(tmsh.TmshNotSent, "more than one object", run(tmsh.TmshCommand{Verb: tmsh.TmshDelete, Component: "ltm pool", Name: "all"}))
	refused(tmsh.TmshNotSent, "no commands", writer.Transaction(ctx, tmsh.TmshApply))
	refused(tmsh.TmshNotSent, "only create, modify and delete", writer.Transaction(ctx, tmsh.TmshApply, tmsh.TmshCommand{Verb: tmsh.TmshReboot}))

	password := tmsh.TmshCommand{Verb: tmsh.TmshModify, Component: "ltm monitor http", Name: "p",
		Arguments: tmsh.TmshArguments{tmsh.TmshWord("password"), secret.SecretToken{Secret: "probe"}}}
	var missing *secret.SecretError
	if err := run(password); !errors.As(err, &missing) || missing.Reason != secret.SecretNoResolver {
		t.Errorf("a command used a secret without a resolver: %v", err)
	}
	providers.Secrets = secret.SecretResolverFunc(func(context.Context, secret.SecretLookup) ([]byte, error) {
		return []byte("sentinel-hunter2"), nil
	})
	writer = driver.Writer(providers)
	refused(tmsh.TmshNotSent, "Use SSH", run(password))

	ended, cancel := context.WithCancel(ctx)
	cancel()
	_, err = writer.Run(ended, tmsh.TmshCommand{Verb: tmsh.TmshReboot})
	refused(tmsh.TmshNotSent, "canceled", err)
}

func checkTmshReads(t *testing.T, ctx context.Context, driver native.TmshDriver, providers native.Providers) {
	t.Helper()
	checkPool := func(output tmsh.TmshOutput, err error) {
		t.Helper()
		settings := []tmsh.TmshSetting{{"load-balancing-mode", "round-robin"}, {"members", "none"}}
		if err != nil || len(output.Entries) != 1 || output.Entries[0].Name != "/Common/web" ||
			output.Entries[0].Header != "ltm pool web" || !reflect.DeepEqual(output.Entries[0].Settings, settings) ||
			!reflect.DeepEqual(output.Warnings, []string{"ltm/pool is deprecated"}) ||
			!reflect.DeepEqual(output.Options, []string{"all-properties"}) {
			t.Fatalf("unexpected pool: %+v, %v", output, err)
		}
	}
	pool := tmsh.TmshQuery{Component: "ltm pool", Name: "/Common/web"}
	checkPool(driver.Read(ctx, providers, pool))
	for _, query := range []tmsh.TmshQuery{
		{Action: tmsh.TmshShow, Component: "ltm pool", Pattern: "/Common/w*", Arguments: tmsh.TmshWords("members")},
		{Component: "ltm pool", Folder: "/Common", WithoutDefaults: true},
	} {
		if _, err := driver.Read(ctx, providers, query); err != nil {
			t.Fatal(err)
		}
	}
	help, err := driver.Read(ctx, providers, tmsh.TmshQuery{Action: tmsh.TmshHelp, Component: "ltm pool"})
	if err != nil || help.Entries != nil || help.Text != "done" {
		t.Fatalf("unexpected manual page: %+v, %v", help, err)
	}
	for text, query := range map[string]tmsh.TmshQuery{
		"01020036:3":           {Component: "sys nothing", Name: "a"},
		"more than one object": {Component: "ltm pool", Name: "all"},
	} {
		if _, err := driver.Read(ctx, providers, query); err == nil || !strings.Contains(err.Error(), text) {
			t.Errorf("expected %q, got %v", text, err)
		}
	}
	checkPool(driver.Read(ctx, providers, pool))
}

func checkTmshChanges(t *testing.T, ctx context.Context, writer native.TmshWriter) {
	t.Helper()
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	for _, verb := range []tmsh.TmshVerb{tmsh.TmshCopy, tmsh.TmshCreate, tmsh.TmshDelete, tmsh.TmshGenerate, tmsh.TmshInstall, tmsh.TmshLoad, tmsh.TmshModify,
		tmsh.TmshMove, tmsh.TmshPublish, tmsh.TmshResetStats, tmsh.TmshRestart, tmsh.TmshRevoke, tmsh.TmshRun, tmsh.TmshSave, tmsh.TmshSendMail, tmsh.TmshStart,
		tmsh.TmshStop, tmsh.TmshUninstall} {
		output, err := writer.Run(ctx, tmsh.TmshCommand{Verb: verb, Component: "ltm pool", Name: "a"})
		must(err)
		if output != "done" {
			t.Errorf("output of %s: %q", verb, output)
		}
	}
	members := tmsh.TmshCommand{Verb: tmsh.TmshModify, Component: "ltm pool", Name: "/Common/web", Arguments: append(
		tmsh.TmshWords("members", "add"),
		tmsh.TmshArguments{tmsh.TmshWord("192.0.2.1:80"), tmsh.TmshWords("description", "two words")})}
	for _, command := range []tmsh.TmshCommand{
		{Verb: tmsh.TmshReboot},
		{Verb: tmsh.TmshShutdown},
		{Verb: tmsh.TmshSaveToFile, Query: &tmsh.TmshQuery{Action: tmsh.TmshShow, Component: "sys connection"}, File: "connections"},
		{Verb: tmsh.TmshDelete, Component: "ltm pool", Pattern: "/Common/w*"},
		members,
	} {
		_, err := writer.Run(ctx, command)
		must(err)
	}
	must(writer.Transaction(ctx, tmsh.TmshValidate, members))
	must(writer.Transaction(ctx, tmsh.TmshApply, members))
	stanza := "ltm data-group internal /Common/a {\n    type string\n}\n"
	must(writer.Merge(ctx, tmsh.TmshApply, stanza))
	must(writer.Merge(ctx, tmsh.TmshValidate, stanza))
	for _, addition := range []string{"", "# edited\n"} {
		changed, err := writer.Edit(ctx, tmsh.TmshApply, "ltm pool", "/Common/web",
			func(text string) (string, error) { return text + addition, nil })
		must(err)
		if changed != (addition != "") {
			t.Errorf("an edit that adds %q returned %t", addition, changed)
		}
	}
}
