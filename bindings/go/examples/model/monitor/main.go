// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func main() {
	log.SetFlags(0)
	expression := "min 1 of { /Common/Checkout/tcp /Common/https }"
	if len(os.Args) > 1 {
		expression = os.Args[1]
	}
	policy, err := model.ParseMonitorPolicy(context.Background(), (bigip.Client{}), expression)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(policy.Mode, policy.Minimum)
	for _, monitor := range policy.Monitors {
		fmt.Println(monitor)
	}
}
