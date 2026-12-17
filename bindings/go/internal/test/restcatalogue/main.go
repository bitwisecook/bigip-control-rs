// SPDX-License-Identifier: MIT

package main

import (
	"bufio"
	"context"
	"fmt"
	"log"
	"os"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
)

func main() {
	client := bigip.Client{}
	ctx := context.Background()
	input := bufio.NewScanner(os.Stdin)
	for input.Scan() {
		fields := strings.Split(input.Text(), "\t")
		target, err := rest.RESTRequestTarget(ctx, client, fields[0], fields[1:], nil)
		if err != nil {
			log.Fatal(err)
		}
		fmt.Println(target)
	}
	if err := input.Err(); err != nil {
		log.Fatal(err)
	}
}
