// Package simhumanoid is a simulated humanoid that behaves as the Unitree G1 does under
// its community Viam driver (erh/viam-unitree), so Disrupt can be tried against one with
// no robot: models disrupt:sim:humanoid-arm, disrupt:sim:humanoid-body,
// disrupt:sim:humanoid-mode and disrupt:sim:humanoid.
//
// What it copies is behaviour, read from that driver's source on 2026-11-27, not code:
//
//   - The arms take a joint target as a position setpoint at once and answer before
//     they get there. A motor's PD loop then pulls each joint to its setpoint, fast,
//     whatever speed a run asked for: MoveOptions are ignored. MoveThroughJointPositions
//     writes each waypoint and waits a fixed 100 ms before the next. Stop changes
//     nothing but the arm's moving flag, so the arm goes on to its last setpoint.
//   - The body (pelvis, legs and waist) is an arm only so it can put its kinematics in
//     the frame system. It is a tree whose end is torso_link, where both arms hang,
//     and every move is refused.
//   - The mode switch has the driver's five positions: zero_torque, damp, sit, stand
//     and walk. On a real robot the first two drop it, unless it hangs on a gantry.
//   - The generic component takes the driver's mode-changing DoCommands and remembers
//     each, so a test can see whether one reached it.
//
// The kinematics come from Unitree's own G1 description (unitreerobotics/unitree_ros,
// BSD-3-Clause; see kinematics/NOTICE), turned into Viam's form by kinematics/generate.py.
package simhumanoid

import (
	_ "embed"
	"fmt"

	"go.viam.com/rdk/referenceframe"
)

//go:embed kinematics/body.json
var bodyJSON []byte

//go:embed kinematics/left_arm.json
var leftArmJSON []byte

//go:embed kinematics/right_arm.json
var rightArmJSON []byte

// BodyKinematics is the body's model: 15 joints in a tree from the pelvis, ending at
// torso_link.
func BodyKinematics(name string) (referenceframe.Model, error) {
	return referenceframe.UnmarshalModelJSON(bodyJSON, name)
}

// ArmKinematics is one arm's model, "left" or "right": 7 joints from torso_link to the
// palm.
func ArmKinematics(side, name string) (referenceframe.Model, error) {
	switch side {
	case "left":
		return referenceframe.UnmarshalModelJSON(leftArmJSON, name)
	case "right":
		return referenceframe.UnmarshalModelJSON(rightArmJSON, name)
	default:
		return nil, fmt.Errorf(`side must be "left" or "right", not %q`, side)
	}
}
