// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model

import (
	"encoding/json"
	"testing"
)

func marshal(t *testing.T, value any) []byte {
	t.Helper()
	data, err := json.Marshal(value)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func TestObjectRefsAreExactKeys(t *testing.T) {
	pool := ObjectRef{Kind: "ltm pool", Name: "/Common/a b in c"}
	member := ObjectRef{Kind: "ltm pool members", Name: "/Common/web1:80", Parent: pool.key()}
	stored := marshal(t, map[ObjectRef]int{pool: 1, member: 2})
	var back map[ObjectRef]int
	if err := json.Unmarshal(stored, &back); err != nil || back[pool] != 1 || back[member] != 2 {
		t.Fatalf("%s became %v: %v", stored, back, err)
	}
	if member.String() != `ltm pool "/Common/a b in c" members /Common/web1:80` {
		t.Fatal(member)
	}
}
