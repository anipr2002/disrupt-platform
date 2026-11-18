// Command slowarm-module serves the spike's slow arm (package slowarm) to viam-server.
package main

import (
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/module"
	"go.viam.com/rdk/resource"

	"disrupt/spikes/motionplanning/slowarm"
)

func main() {
	module.ModularMain(resource.APIModel{API: arm.API, Model: slowarm.Model})
}
