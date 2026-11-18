"""Asks a viam-server running e2e/fixtures/scene-machine.json where each frame is, with
the arm's joints at a few positions, and writes what it says for the scene's unit tests
(src/lib/scene/fixtures/scene-machine.poses.json). Run it again after changing that
configuration:

    viam-server -config e2e/fixtures/scene-machine.json &
    ../../target/python-sdk/bin/python -I e2e/fixtures/capture-scene-poses.py \
        src/lib/scene/fixtures/scene-machine.poses.json

The poses are viam-server's own answers, so the tests check this app's forward
kinematics against viam's, not against itself.
"""

import asyncio
import json
import sys

from google.protobuf.json_format import MessageToDict
from viam.components.arm import Arm
from viam.proto.common import Pose, PoseInFrame
from viam.proto.component.arm import JointPositions
from viam.proto.robot import GetPoseRequest, TransformPoseRequest
from viam.robot.client import RobotClient
from viam.rpc.dial import DialOptions

FRAMES = ["table", "arm1", "gripper1", "cam1", "ball"]
JOINTS = [
    [0, 0, 0, 0, 0, 0],
    [30, -45, 60, 10, -20, 90],
    [-120, 10, -80, 45, 170, -30],
]


def pose(message):
    return MessageToDict(message, always_print_fields_with_no_presence=True)


async def main(out):
    robot = await RobotClient.at_address(
        "localhost:18100",
        RobotClient.Options(
            disable_sessions=True,
            dial_options=DialOptions(disable_webrtc=True, allow_insecure_downgrade=True),
        ),
    )
    service = robot._client
    arm = Arm.from_robot(robot, "arm1")
    cases = []
    for joints in JOINTS:
        await arm.move_to_joint_positions(JointPositions(values=joints))
        poses = {}
        for name in FRAMES:
            reply = await service.GetPose(
                GetPoseRequest(component_name=name, destination_frame="world")
            )
            poses[name] = pose(reply.pose.pose)
        reply = await service.TransformPose(
            TransformPoseRequest(
                source=PoseInFrame(reference_frame="arm1_origin", pose=Pose(o_z=1)),
                destination="world",
            )
        )
        poses["arm1_origin"] = pose(reply.pose.pose)
        cases.append(
            {
                "joints": list((await arm.get_joint_positions()).values),
                "poses": poses,
                "arm_geometries": [pose(g) for g in await arm.get_geometries()],
            }
        )
    await arm.move_to_joint_positions(JointPositions(values=JOINTS[0]))
    await robot.close()
    with open(out, "w") as file:
        json.dump({"cases": cases}, file, indent=1)
        file.write("\n")


asyncio.run(main(sys.argv[1]))
