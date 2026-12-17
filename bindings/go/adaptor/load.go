// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor

import (
	"context"
	"encoding/json"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// LoadOptions sets how much to load.
type LoadOptions struct {
	// Follow lists the links to follow, such as "default-pool.members.node".
	// The load reads all objects of each kind that it follows.
	Follow []string
	// Whole says that the source covers all partitions of the full
	// configuration. The source is the access of the account, or a text file.
	// Only then can an object be model.ErrNotFound, or can a draft delete it
	// safely.
	//
	// A UCS archive always covers everything. A live device never proves that
	// an object is unused, because the load does not read all kinds.
	Whole bool
}

// Load reads all objects of a kind, and the kinds that the options follow, into
// one view. The adaptor must use an archive or the native REST driver.
func (adaptor Adaptor) Load(ctx context.Context, kind string, options LoadOptions) (*model.View, error) {
	input := struct {
		Driver    transport.ReadDriver `json:"driver"`
		Authority string               `json:"authority"`
		Kind      string               `json:"kind"`
		Follow    []string             `json:"follow,omitempty"`
		Whole     bool                 `json:"whole"`
	}{adaptor.settings(), adaptor.authority, kind, options.Follow, options.Whole}
	var raw json.RawMessage
	if err := adaptor.invoke(ctx, "object_view", input, &raw); err != nil {
		return nil, err
	}
	return model.ReadView(adaptor.client, raw)
}
