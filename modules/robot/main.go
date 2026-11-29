// Command disrupt-robot is Disrupt's module for viam-server.
//
// It holds twenty models: disrupt:sim:encoder (see package simencoder), an encoder on a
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
// a real arm's driver should and viam-server's own simulated arm does not; and
// disrupt:sim:humanoid-arm, disrupt:sim:humanoid-body, disrupt:sim:humanoid-mode and
// disrupt:sim:humanoid (see package simhumanoid), a humanoid that behaves as a Unitree
// G1 does under its community driver; and disrupt:sim:workbench,
// disrupt:sim:workbench-world, disrupt:sim:workbench-camera, disrupt:sim:lidar and
// disrupt:sim:radar (see package workbench), a factory workbench where that G1 sweeps a
// slab of balls, with the world it stands in, an overhead camera, a lidar on its head and
// a safety radar watching the aisle.
package main

import (
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/components/base"
	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/components/encoder"
	genericcomponent "go.viam.com/rdk/components/generic"
	"go.viam.com/rdk/components/movementsensor"
	"go.viam.com/rdk/components/sensor"
	toggleswitch "go.viam.com/rdk/components/switch"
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
	"disrupt/robot/simhumanoid"
	"disrupt/robot/simobstacles"
	"disrupt/robot/simrover"
	"disrupt/robot/simsegments"
	"disrupt/robot/workbench"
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
		resource.APIModel{API: arm.API, Model: simhumanoid.ArmModel},
		resource.APIModel{API: arm.API, Model: simhumanoid.BodyModel},
		resource.APIModel{API: toggleswitch.API, Model: simhumanoid.ModeModel},
		resource.APIModel{API: genericcomponent.API, Model: simhumanoid.GenericModel},
		resource.APIModel{API: sensor.API, Model: workbench.Model},
		resource.APIModel{API: worldstatestore.API, Model: workbench.WorldModel},
		resource.APIModel{API: camera.API, Model: workbench.CameraModel},
		resource.APIModel{API: camera.API, Model: workbench.LidarModel},
		resource.APIModel{API: sensor.API, Model: workbench.RadarModel},
	)
}
