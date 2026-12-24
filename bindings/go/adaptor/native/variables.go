// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import "strconv"

// VariableType is the type of the value of a database variable.
type VariableType uint32

// The types of a value.
const (
	VariableUnset VariableType = iota
	VariableFlag
	VariableWord
	VariableNumber
	VariableLargeNumber
	VariableAddress
	VariablePorts
	VariableText
	VariableOutside
)

// VariableValue is the value of a database variable. Read only the members of
// its type.
type VariableValue struct {
	Type        VariableType
	Flag        bool
	Number      int64
	LargeNumber uint64
	Text        string
}

// RangeType is the type of the range of a database variable.
type RangeType uint32

// The types of a range.
const (
	RangeOther RangeType = iota
	RangeWords
	RangeInteger
	RangeText
	RangeAddress
	RangePorts
)

// VariableRange has the values that the device permits for a database variable.
type VariableRange struct {
	Type RangeType
	// Words are the words of a RangeWords, in the order of the device.
	Words []string
	// Min and Max are the limits of a RangeInteger, or of the number of
	// characters of a RangeText. The type of a limit that the device does not
	// give is VariableUnset.
	Min, Max VariableValue
	// Text is the range for a person.
	Text string
}

func (value VariableValue) String() string {
	switch value.Type {
	case VariableNumber:
		return strconv.FormatInt(value.Number, 10)
	case VariableLargeNumber:
		return strconv.FormatUint(value.LargeNumber, 10)
	default:
		return value.Text
	}
}

// variablePart selects what the library reads of a database variable.
type variablePart int

const (
	partRange variablePart = iota
	partValue
	partDefault
)

// Variable returns the value of a database variable in its own type. It returns
// the error of [View.FieldError] if the source does not give the value or its
// range, and for a secret.
func (view *View) Variable(variable *Observation) (VariableValue, error) {
	value, _, err := view.variable(variable, partValue)
	return value, err
}

// VariableDefault returns the default of the device in its own type. It returns
// an error as [View.Variable] does.
func (view *View) VariableDefault(variable *Observation) (VariableValue, error) {
	value, _, err := view.variable(variable, partDefault)
	return value, err
}

// VariablePermits returns the values that the device permits for a database
// variable, also for a secret.
func (view *View) VariablePermits(variable *Observation) (VariableRange, error) {
	_, permits, err := view.variable(variable, partRange)
	return permits, err
}

func (view *View) variable(variable *Observation, part variablePart) (VariableValue, VariableRange, error) {
	library, err := view.owned(variable)
	if err != nil {
		return VariableValue{}, VariableRange{}, err
	}
	return library.variable(variable.lent, part)
}
