// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import (
	"encoding/json"
	"strconv"
)

// StatisticsObject identifies an object or a nested part in a statistics result.
// Name is nil for a singleton. Parent distinguishes parts that have the same name.
type StatisticsObject struct {
	Kind   string            `json:"kind"`
	Name   *string           `json:"name"`
	Parent *StatisticsObject `json:"parent"`
}

// StatisticSample holds the values of one joined row. TimeUnixNS is an exact
// signed decimal time in nanoseconds from the Unix epoch. Time and counter
// epoch are nil when the device did not establish them.
type StatisticSample struct {
	Object     StatisticsObject `json:"object"`
	Source     string           `json:"source"`
	Epoch      *string          `json:"epoch"`
	TimeUnixNS *string          `json:"time_unix_ns"`
	Values     map[string]Value
}

// UnmarshalJSON preserves integer counters without reading them through float64.
func (sample *StatisticSample) UnmarshalJSON(data []byte) error {
	type sampleFields StatisticSample
	record := struct {
		*sampleFields
		Raw map[string]json.RawMessage `json:"values"`
	}{sampleFields: (*sampleFields)(sample)}
	if err := json.Unmarshal(data, &record); err != nil {
		return err
	}
	sample.Values = make(map[string]Value, len(record.Raw))
	for name, raw := range record.Raw {
		if len(raw) != 0 && raw[0] == '"' {
			var text string
			if err := json.Unmarshal(raw, &text); err != nil {
				return err
			}
			sample.Values[name] = Text(text)
		} else {
			number, err := strconv.ParseInt(string(raw), 10, 64)
			if err != nil {
				return err
			}
			sample.Values[name] = Integer(number)
		}
	}
	return nil
}

// UnjoinedStatisticRow is a row whose keys found zero or multiple matches.
type UnjoinedStatisticRow struct {
	Kind    string             `json:"kind"`
	Keys    map[string]string  `json:"keys"`
	Matches []StatisticsObject `json:"matches"`
}

// RefusedStatistic is a field with a value that the catalogue could not decode.
type RefusedStatistic struct {
	Object    StatisticsObject `json:"object"`
	Statistic string           `json:"statistic"`
	Text      string           `json:"text"`
}

// Statistics is a read of one kind joined to the supplied configuration view.
type Statistics struct {
	View      *View                  `json:"-"`
	Authority string                 `json:"authority"`
	Samples   []StatisticSample      `json:"samples"`
	Unjoined  []UnjoinedStatisticRow `json:"unjoined"`
	Refused   []RefusedStatistic     `json:"refused"`
}
