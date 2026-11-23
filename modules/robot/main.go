// Command disrupt-robot is Disrupt's module for viam-server.
//
// It holds eleven models: disrupt:sim:encoder (see package simencoder), an encoder on a
// simulated motor, so viam-server's control loops can be run and tuned with no
// hardware; disrupt:robot:access (see package access), which serves the machine's log
// and configuration file to Disrupt, as viam-server's own API cannot;
// disrupt:robot:sampler (see package sampler), which reads components on the machine
// many times a second and times each reading there; disrupt:sim:clock (see package
// simclock), a sensor that reads the machine's clock, to check how well times line up;
// disrupt:sim:obstacles (see package simobstacles), a world state store holding
// the obstacles its configuration gives it, still, or silent when told to be; and
// disrupt:sim:clockcamera (see package clockcamera), a camera whose every picture
// shows when it was taken; disrupt:sim:segments (see package simsegments), a
// vision service that finds the objects its configuration gives it in 3D; and
// disrupt:sim:boardcamera (see package boardcamera), a camera that sees a checkerboard
// through a lens it knows exactly, to check a calibration against;
// disrupt:sim:base and disrupt:sim:odometry (see package simrover), a rover that
// moves where it is driven and a movement sensor that says where it is; and
// disrupt:sim:arm (see package simarm), an arm that moves no faster than a run asks, as
// a real arm's driver should and viam-server's own simulated arm does not.
package main

import (
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/components/base"
	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/components/encoder"
	"go.viam.com/rdk/components/movementsensor"
	"go.viam.com/rdk/components/sensor"
	"go.viam.com/rdk/module"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/generic"
	"go.viam.com/rdk/services/vision"
	"go.viam.com/rdk/services/worldstatestore"

	"disrupt/robot/access"
	"disrupt/robot/boardcamera"
	"disrupt/robot/clockcamera"
	"disrupt/robot/sampler"
	"disrupt/robot/simarm"
	"disrupt/robot/simclock"
	"disrupt/robot/simencoder"
	"disrupt/robot/simobstacles"
	"disrupt/robot/simrover"
	"disrupt/robot/simsegments"
)

func main() {
	module.ModularMain(
		resource.APIModel{API: encoder.API, Model: simencoder.Model},
		resource.APIModel{API: generic.API, Model: access.Model},
		resource.APIModel{API: generic.API, Model: sampler.Model},
		resource.APIModel{API: sensor.API, Model: simclock.Model},
		resource.APIModel{API: worldstatestore.API, Model: simobstacles.Model},
		resource.APIModel{API: camera.API, Model: clockcamera.Model},
		resource.APIModel{API: vision.API, Model: simsegments.Model},
		resource.APIModel{API: camera.API, Model: boardcamera.Model},
		resource.APIModel{API: base.API, Model: simrover.BaseModel},
		resource.APIModel{API: movementsensor.API, Model: simrover.OdometryModel},
		resource.APIModel{API: arm.API, Model: simarm.Model},
	)
}
