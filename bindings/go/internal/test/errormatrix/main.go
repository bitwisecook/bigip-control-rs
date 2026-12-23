// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

// Command errormatrix fails one exchange of the program in each way, for
// bindings/tests/test_error_matrix.py.
package main

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"log"
	"net/http"
	"os"
	"strconv"
	"strings"
	"sync/atomic"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const (
	pool = "/P/checkout"
	web1 = "/P/web1:8443"
)

var faults = map[string][2]string{
	"rest-transaction": {"PATCH", "/mgmt/tm/transaction/"},
	"rest-read":        {"GET", "/mgmt/tm/ltm/pool"},
}

type faulty struct {
	lab    *native.FixtureDevice
	fault  [2]string
	apply  bool
	status int
	body   string
	sends  atomic.Int64
}

func (exchange *faulty) Send(ctx context.Context, request *transport.Request) (*transport.Response, error) {
	if request.Method != exchange.fault[0] || !strings.Contains(request.Target, exchange.fault[1]) {
		return exchange.lab.Send(ctx, request)
	}
	exchange.sends.Add(1)
	if exchange.apply {
		if _, err := exchange.lab.Send(ctx, request); err != nil {
			return nil, err
		}
	}
	if exchange.status == 0 {
		return nil, errors.New("no reply")
	}
	header := http.Header{"Content-Type": {"application/json"}}
	return &transport.Response{Status: exchange.status, Header: header, Body: []byte(exchange.body)}, nil
}

// shown gives the fields of an error of the library. Another error ends the program.
func shown(err error) string {
	kind := "error"
	var problem *bigip.Error
	var doubt *bigip.InDoubtError
	if errors.As(err, &doubt) {
		kind, problem = "in-doubt", doubt.LastAttempt()
	} else if !errors.As(err, &problem) {
		log.Fatalf("%T: %v", err, err)
	}
	return fmt.Sprintf("%s,%s,%s,%s,%s,%t", kind, problem.Class, problem.Code, problem.Delivery, problem.Retry,
		bigip.Retryable(err))
}

func ended(outcome *native.Outcome, err error) string {
	if err != nil {
		return shown(err)
	}
	defer outcome.Close()
	if outcome.Committed() {
		return "committed"
	}
	return "unchanged"
}

func write(ctx context.Context, adaptor *native.Adaptor, device *native.Device, lab *native.FixtureDevice) ([]string, error) {
	key, err := device.Key("ltm/pool", pool)
	if err != nil {
		return nil, err
	}
	tx, err := device.Transaction("")
	if err != nil {
		return nil, err
	}
	defer tx.Close()
	if err := tx.Set(key, []string{"members", web1, "ratio"}, native.Integer(5)); err != nil {
		return nil, err
	}
	if err := tx.Load(ctx); err != nil {
		return nil, err
	}
	out := []string{"result=" + ended(tx.Commit(ctx))}
	ratio, _ := lab.Ratio(pool, web1)
	run, ok := tx.Run()
	if !ok {
		return nil, errors.New("the transaction has no run")
	}
	status, err := run.Status(ctx)
	if err != nil {
		return nil, err
	}
	out = append(out, fmt.Sprintf("applied=%t", ratio == 5), "state="+status.State)
	if status.State != "in-doubt" {
		return out, nil
	}
	if _, err := adaptor.Recover(ctx); err != nil {
		return nil, err
	}
	later, err := adaptor.Run(ctx, run.ID())
	if err != nil {
		return nil, err
	}
	out = append(out, "recovered="+ended(later.Outcome(ctx)))
	status, err = later.Status(ctx)
	return append(out, "recovered_state="+status.State), err
}

func read(ctx context.Context, device *native.Device) ([]string, error) {
	key, err := device.Key("ltm/pool", pool)
	if err != nil {
		return nil, err
	}
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{key}})
	if err != nil {
		return []string{"result=" + shown(err)}, nil
	}
	observed, ok := view.Get(key)
	if !ok {
		return nil, errors.New("the view has no pool")
	}
	return []string{"result=" + observed.Presence().String()}, nil
}

func run(ctx context.Context, line string) error {
	fields := strings.Split(line, "\t")
	route, _, _ := strings.Cut(fields[0], "/")
	status, err := strconv.Atoi(fields[2])
	if err != nil {
		return err
	}
	lab, err := native.NewFixturePool(pool, []native.FixtureMember{{Name: web1, Ratio: 2}})
	if err != nil {
		return err
	}
	defer lab.Close()
	exchange := &faulty{lab: lab, fault: faults[route], apply: fields[1] == "apply", status: status, body: fields[3]}
	connection, err := native.Exchange(exchange, false)
	if err != nil {
		return err
	}
	defer connection.Close()
	adaptor, err := native.Open(ctx, native.Drivers{"east-a": {native.RestDriver{Connection: connection}}}, native.Providers{})
	if err != nil {
		return err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("east-a")
	if err != nil {
		return err
	}
	var out []string
	if route == "rest-read" {
		out, err = read(ctx, device)
	} else {
		out, err = write(ctx, adaptor, device, lab)
	}
	if err != nil {
		return fmt.Errorf("%s: %w", fields[0], err)
	}
	fmt.Printf("%s\t%s\tsends=%d\n", fields[0], strings.Join(out, "\t"), exchange.sends.Load())
	return nil
}

func main() {
	input := bufio.NewScanner(os.Stdin)
	for input.Scan() {
		if err := run(context.Background(), input.Text()); err != nil {
			log.Fatal(err)
		}
	}
	if err := input.Err(); err != nil {
		log.Fatal(err)
	}
}
