"""Writes the simulated humanoid's kinematics from Unitree's G1 description.

Reads g1_29dof_rev_1_0.urdf from unitreerobotics/unitree_ros (BSD-3-Clause; see
NOTICE beside this file) and writes three Viam kinematics files beside it:

- body.json: the pelvis, legs and waist, 15 joints, a tree whose output frame is
  torso_link, where the arms hang.
- left_arm.json, right_arm.json: each arm's 7 joints, from torso_link to the palm.

Only the joints' origins, axes and limits come from the URDF. Its meshes are not
used: each link that matters gets a box or capsule of our own, about the size of the
real one, so plans keep the arms off the torso and the Scene shows a figure.

A URDF joint becomes three frames: a link holding the joint's origin
(`<joint>_origin`), the joint, and a link named for the URDF's child link. Every
branch so has the same depth per joint, and viam-server, which orders a tree's
inputs breadth first with each frame's children by name, orders the body's joints
as the G1's own driver does: left_hip_pitch, right_hip_pitch, waist_yaw, ...

Run with the system's Python, which has a working XML parser:

    /usr/bin/python3 -I generate.py path/to/g1_29dof_rev_1_0.urdf
"""

import json
import math
import os
import sys
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))

# Shapes of our own, in millimetres, centred relative to the start of the link they
# are on. Capsules lie along z unless turned.
ALONG_X = {"type": "ov_degrees", "value": {"x": 1, "y": 0, "z": 0, "th": 0}}
SHAPES = {
    "pelvis": {"type": "box", "x": 120, "y": 190, "z": 110, "translation": {"x": 0, "y": 0, "z": -40}},
    "torso_link": {"type": "box", "x": 130, "y": 170, "z": 300, "translation": {"x": 0, "y": 0, "z": 160}},
    "left_hip_yaw_link": {"type": "capsule", "r": 45, "l": 260, "translation": {"x": -40, "y": 0, "z": -90}},
    "right_hip_yaw_link": {"type": "capsule", "r": 45, "l": 260, "translation": {"x": -40, "y": 0, "z": -90}},
    "left_knee_link": {"type": "capsule", "r": 40, "l": 320, "translation": {"x": 0, "y": 0, "z": -150}},
    "right_knee_link": {"type": "capsule", "r": 40, "l": 320, "translation": {"x": 0, "y": 0, "z": -150}},
    "left_ankle_roll_link": {"type": "box", "x": 220, "y": 80, "z": 40, "translation": {"x": 35, "y": 0, "z": -25}},
    "right_ankle_roll_link": {"type": "box", "x": 220, "y": 80, "z": 40, "translation": {"x": 35, "y": 0, "z": -25}},
    "left_shoulder_roll_link": {"type": "capsule", "r": 35, "l": 200, "translation": {"x": 0, "y": 6, "z": -100}},
    "right_shoulder_roll_link": {"type": "capsule", "r": 35, "l": 200, "translation": {"x": 0, "y": -6, "z": -100}},
    "left_elbow_link": {"type": "capsule", "r": 30, "l": 230, "translation": {"x": 110, "y": 0, "z": -10}, "orientation": ALONG_X},
    "right_elbow_link": {"type": "capsule", "r": 30, "l": 230, "translation": {"x": 110, "y": 0, "z": -10}, "orientation": ALONG_X},
}

BODY_JOINTS = {
    "left_hip_pitch_joint", "left_hip_roll_joint", "left_hip_yaw_joint", "left_knee_joint",
    "left_ankle_pitch_joint", "left_ankle_roll_joint",
    "right_hip_pitch_joint", "right_hip_roll_joint", "right_hip_yaw_joint", "right_knee_joint",
    "right_ankle_pitch_joint", "right_ankle_roll_joint",
    "waist_yaw_joint", "waist_roll_joint", "waist_pitch_joint",
}


def quaternion(rpy):
    """URDF's roll, pitch and yaw (about fixed x, then y, then z) as a quaternion."""
    r, p, y = (float(v) for v in rpy.split())
    cr, sr = math.cos(r / 2), math.sin(r / 2)
    cp, sp = math.cos(p / 2), math.sin(p / 2)
    cy, sy = math.cos(y / 2), math.sin(y / 2)
    return {
        "w": cr * cp * cy + sr * sp * sy,
        "x": sr * cp * cy - cr * sp * sy,
        "y": cr * sp * cy + sr * cp * sy,
        "z": cr * cp * sy - sr * sp * cy,
    }


def mm(xyz):
    x, y, z = (round(float(v) * 1000, 4) for v in xyz.split())
    return {"x": x, "y": y, "z": z}


def link(id, parent, translation=None, orientation=None):
    out = {"id": id, "parent": parent, "translation": translation or {"x": 0, "y": 0, "z": 0}}
    if orientation:
        out["orientation"] = orientation
    if id in SHAPES:
        out["geometry"] = SHAPES[id]
    return out


def convert(joints, root, parent_of_root, name, output):
    """The Viam model of `joints`, URDF joints in order from `root`."""
    links, viam_joints = [link(root, parent_of_root)] if root else [], []
    for j in joints:
        origin = j.find("origin")
        rpy = origin.get("rpy", "0 0 0")
        orientation = None
        if any(abs(float(v)) > 1e-12 for v in rpy.split()):
            orientation = {"type": "quaternion", "value": quaternion(rpy)}
        parent = j.find("parent").get("link")
        if parent not in {l["id"] for l in links}:
            parent = "world"
        jid = j.get("name")
        child = j.find("child").get("link")
        links.append(link(f"{jid}_origin", parent, mm(origin.get("xyz", "0 0 0")), orientation))
        if j.get("type") == "fixed":
            links.append(link(child, f"{jid}_origin"))
            continue
        axis = [float(v) for v in j.find("axis").get("xyz").split()]
        limit = j.find("limit")
        viam_joints.append({
            "id": jid,
            "type": "revolute",
            "parent": f"{jid}_origin",
            "axis": {"x": axis[0], "y": axis[1], "z": axis[2]},
            "min": round(math.degrees(float(limit.get("lower"))), 4),
            "max": round(math.degrees(float(limit.get("upper"))), 4),
        })
        links.append(link(child, jid))
    model = {"name": name, "kinematic_param_type": "SVA", "links": links, "joints": viam_joints}
    if output:
        model["output_frames"] = [output]
    return model


def main():
    root = ET.parse(sys.argv[1]).getroot()
    joints = {j.get("name"): j for j in root.findall("joint")}
    body = [j for name, j in joints.items() if name in BODY_JOINTS]
    write("body.json", convert(body, "pelvis", "world", "g1_body", "torso_link"))
    for side in ("left", "right"):
        names = [f"{side}_{n}_joint" for n in (
            "shoulder_pitch", "shoulder_roll", "shoulder_yaw", "elbow",
            "wrist_roll", "wrist_pitch", "wrist_yaw", "hand_palm")]
        write(f"{side}_arm.json", convert([joints[n] for n in names], None, None, f"g1_{side}_arm", None))


def write(name, model):
    with open(os.path.join(HERE, name), "w") as f:
        json.dump(model, f, indent=1)
        f.write("\n")


if __name__ == "__main__":
    main()
