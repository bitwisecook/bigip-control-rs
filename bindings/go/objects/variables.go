// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package objects

import (
	"strconv"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// VariableValue is the value of a database variable in its own type. It is nil
// for no value. A type switch gives the value:
//
//	switch value := value.(type) {
//	case objects.VariableFlag:        // one of two opposite words, as a bool
//	case objects.VariableInteger:     // an int64
//	case objects.VariableLargeInteger: // a uint64 above the largest int64
//	case objects.VariableAddress:     // a model.Address
//	case objects.VariableText:        // a word, ports or other text
//	case objects.OutsideRange:        // a text that the range does not permit
//	}
type VariableValue interface {
	// String returns the value for a person.
	String() string
	variableValue()
}

type (
	// VariableFlag is true for a word such as enable.
	VariableFlag bool
	// VariableInteger is a whole number.
	VariableInteger int64
	// VariableLargeInteger is a whole number above the largest int64.
	VariableLargeInteger uint64
	// VariableText is a word, ports or other text.
	VariableText string
	// VariableAddress is an address with its route domain.
	VariableAddress struct{ model.Address }
	// OutsideRange is a value that the device has and that its range does not
	// permit.
	OutsideRange struct{ Text string }
)

func (VariableFlag) variableValue()         {}
func (VariableInteger) variableValue()      {}
func (VariableLargeInteger) variableValue() {}
func (VariableText) variableValue()         {}
func (VariableAddress) variableValue()      {}
func (OutsideRange) variableValue()         {}

func (value VariableFlag) String() string         { return strconv.FormatBool(bool(value)) }
func (value VariableInteger) String() string      { return strconv.FormatInt(int64(value), 10) }
func (value VariableLargeInteger) String() string { return strconv.FormatUint(uint64(value), 10) }
func (value VariableText) String() string         { return string(value) }
func (value OutsideRange) String() string         { return value.Text }

// TypedValue returns the value in its own type. [SysDB.Value] returns the text of
// the device. It returns an error for a secret, and if the source does not give
// the range, such as an SCF.
func (variable SysDB) TypedValue() (VariableValue, error) {
	return typedVariable(variable, (*native.View).Variable)
}

// TypedDefault returns the default of the device in its own type. It returns an
// error as [SysDB.TypedValue] does.
func (variable SysDB) TypedDefault() (VariableValue, error) {
	return typedVariable(variable, (*native.View).VariableDefault)
}

// Permits returns the values that the device permits, also for a secret.
func (variable SysDB) Permits() (native.VariableRange, error) {
	if variable.view == nil || variable.facts == nil {
		return native.VariableRange{}, noObject()
	}
	return variable.view.VariablePermits(variable.facts)
}

func typedVariable(variable SysDB, read func(*native.View, *native.Observation) (native.VariableValue, error)) (VariableValue, error) {
	if variable.view == nil || variable.facts == nil {
		return nil, noObject()
	}
	value, err := read(variable.view, variable.facts)
	if err != nil {
		return nil, err
	}
	switch value.Type {
	case native.VariableUnset:
		return nil, nil
	case native.VariableFlag:
		return VariableFlag(value.Flag), nil
	case native.VariableNumber:
		return VariableInteger(value.Number), nil
	case native.VariableLargeNumber:
		return VariableLargeInteger(value.LargeNumber), nil
	case native.VariableOutside:
		return OutsideRange{value.Text}, nil
	case native.VariableAddress:
		address, err := model.ParseAddress(value.Text)
		if err != nil {
			return nil, err
		}
		return VariableAddress{address}, nil
	default:
		return VariableText(value.Text), nil
	}
}
