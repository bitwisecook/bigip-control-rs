// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func main() {
	expression := "min 1 of { /Common/Checkout/tcp /Common/https }"
	if len(os.Args) > 1 {
		expression = os.Args[1]
	}
	policy, err := (bigip.Client{}).ParseMonitorPolicy(context.Background(), expression)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(policy.Mode, policy.Minimum)
	for _, monitor := range policy.Monitors {
		fmt.Println(monitor)
	}
}
