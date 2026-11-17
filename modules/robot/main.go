// Command disrupt-robot is Disrupt's module for viam-server.
//
// It holds two models: disrupt:sim:encoder (see package simencoder), an encoder on a
// simulated motor, so viam-server's control loops can be run and tuned with no
// hardware; and disrupt:robot:access (see package access), which serves the machine's
// log and configuration file to Disrupt, as viam-server's own API cannot.
package main

import (
	"go.viam.com/rdk/components/encoder"
	"go.viam.com/rdk/module"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/generic"

	"disrupt/robot/access"
	"disrupt/robot/simencoder"
)

func main() {
	module.ModularMain(
		resource.APIModel{API: encoder.API, Model: simencoder.Model},
		resource.APIModel{API: generic.API, Model: access.Model},
	)
}
