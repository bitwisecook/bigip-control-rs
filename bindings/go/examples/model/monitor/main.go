// SPDX-License-Identifier: MIT

// Command monitor shows the parts of a monitor expression.
//
// The program does not connect to a device. The argument is an expression in the syntax of
// tmsh. Without an argument, the program uses an example.
//
//	go run ./model/monitor "min 1 of { /Common/http /Common/https }"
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

	// This rule accepts a member if one of its two monitors succeeds.
	expression := "min 1 of { /Common/Checkout/tcp /Common/https }"
	if len(os.Args) > 1 {
		expression = os.Args[1]
	}

	// Read the expression with the rules of BIG-IP. A wrong expression gives an error.
	policy, err := model.ParseMonitorPolicy(context.Background(), (bigip.Client{}), expression)
	if err != nil {
		log.Fatal(err)
	}

	// The mode is at_least for this rule, and the minimum is the number after min.
	fmt.Println(policy.Mode, policy.Minimum)
	for _, monitor := range policy.Monitors {
		fmt.Println(monitor)
	}
}
