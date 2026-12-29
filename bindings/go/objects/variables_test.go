// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package objects_test

import (
	"math"
	"strings"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func TestADatabaseVariableHasItsOwnType(t *testing.T) {
	view := loadFrom(t, "../../../fixtures/variables/backup.ucs", native.LoadOptions{Kinds: []string{objects.KindSysDB}})
	variable := func(name string) objects.SysDB {
		t.Helper()
		return must[objects.SysDB](t)(objects.Get[objects.SysDB](view, name))
	}
	for name, want := range map[string]struct {
		value, initial objects.VariableValue
		permits        native.RangeType
	}{
		"lab.switch": {objects.VariableFlag(true), objects.VariableFlag(false), native.RangeWords},
		"lab.color":  {objects.VariableText("green"), objects.VariableText("blue"), native.RangeWords},
		"lab.count":  {objects.OutsideRange{Text: "17"}, objects.VariableInteger(-1), native.RangeInteger},
		"lab.large":  {objects.VariableInteger(7), objects.VariableLargeInteger(math.MaxUint64), native.RangeInteger},
	} {
		found := variable(name)
		if value := must[objects.VariableValue](t)(found.TypedValue()); value != want.value {
			t.Errorf("%s: value %#v", name, value)
		}
		if value := must[objects.VariableValue](t)(found.TypedDefault()); value != want.initial {
			t.Errorf("%s: default %#v", name, value)
		}
		if permits := must[native.VariableRange](t)(found.Permits()); permits.Type != want.permits {
			t.Errorf("%s: %#v", name, permits)
		}
	}

	address := variable("lab.address")
	value, ok := must[objects.VariableValue](t)(address.TypedValue()).(objects.VariableAddress)
	if !ok || value.String() != "192.0.2.1%2" {
		t.Errorf("address %#v", value)
	}
	if value := must[objects.VariableValue](t)(address.TypedDefault()); value != nil {
		t.Errorf("no value is %#v", value)
	}

	color := must[native.VariableRange](t)(variable("lab.color").Permits())
	if strings.Join(color.Words, " ") != "blue green" || color.Text != "one of blue, green" {
		t.Errorf("words %#v", color)
	}
	count := must[native.VariableRange](t)(variable("lab.count").Permits())
	if count.Min.Number != -1 || count.Max.Number != 16 {
		t.Errorf("limits %#v", count)
	}
	large := must[native.VariableRange](t)(variable("lab.large").Permits())
	if large.Min.Type != native.VariableUnset {
		t.Errorf("limits %#v", large)
	}
}

func TestTheValueOfASecretVariableIsAnError(t *testing.T) {
	view := loadFrom(t, "../../../fixtures/variables/backup.ucs", native.LoadOptions{Kinds: []string{objects.KindSysDB}})
	secret := must[objects.SysDB](t)(objects.Get[objects.SysDB](view, "lab.password"))
	if value, err := secret.TypedValue(); err == nil || value != nil || strings.Contains(err.Error(), "hunter2") {
		t.Errorf("%#v, %v", value, err)
	}
	if permits := must[native.VariableRange](t)(secret.Permits()); permits.Type != native.RangeText {
		t.Errorf("%#v", permits)
	}
	if _, err := (objects.SysDB{}).TypedValue(); err == nil {
		t.Error("a variable without an object has a value")
	}
}
