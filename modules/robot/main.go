// Command disrupt-robot is Disrupt's module for viam-server.
//
// For now it holds one model, disrupt:sim:encoder (see package simencoder): an
// encoder on a simulated motor, so viam-server's control loops can be run and tuned
// with no hardware.
package main

import (
	"go.viam.com/rdk/components/encoder"
	"go.viam.com/rdk/module"
	"go.viam.com/rdk/resource"

	"disrupt/robot/simencoder"
)

func main() {
	module.ModularMain(resource.APIModel{API: encoder.API, Model: simencoder.Model})
}
