#!/usr/bin/env bash
# Makes the real URDFs in this folder again from their makers' repositories at pinned
# commits, expanding xacro where they need it (Foxglove does not run xacro, so the
# fixtures are what /robot_description carries). Needs git, Docker and the internet.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
T="$ROOT/target/urdf-sources"
mkdir -p "$T"

# ROBOTIS-GIT/turtlebot3, branch jazzy, Apache-2.0.
TB3=0c0be84e3f5c3194fb2adea8426a58a96060eab5
# UniversalRobots/Universal_Robots_ROS2_Description, branch jazzy, BSD-3-Clause.
UR=3852128295499b52f38f82171f5ff3f21ecdfa22
# unitreerobotics/unitree_ros, the commit scripts/robot-meshes/ builds the G1 from.
G1=ed3803887b2690d445b534084df0c50d7507d76a

fetch() { # repository folder commit [sparse path]
  if [ ! -d "$T/$2/.git" ]; then
    git clone -q --filter=blob:none --no-checkout "https://github.com/$1" "$T/$2"
  fi
  if [ $# -gt 3 ]; then git -C "$T/$2" sparse-checkout set "$4"; fi
  git -C "$T/$2" -c advice.detachedHead=false checkout -q "$3"
}
fetch ROBOTIS-GIT/turtlebot3 tb3 "$TB3" turtlebot3_description
fetch UniversalRobots/Universal_Robots_ROS2_Description ur "$UR"
fetch unitreerobotics/unitree_ros unitree "$G1" robots/g1_description

cp "$T/unitree/robots/g1_description/g1_29dof.urdf" "$HERE/unitree_g1_29dof.urdf"

# xacro, in ROS 2 Jazzy's own image; ur_description found by xacro's $(find) through an
# ament index made for the checkout.
docker run --rm -v "$T:/src:ro" -v "$HERE:/out" ros:jazzy-ros-base bash -c '
  set -e
  apt-get update -qq && apt-get install -y -qq --no-install-recommends ros-jazzy-xacro > /dev/null
  source /opt/ros/jazzy/setup.bash
  mkdir -p /ws/share/ament_index/resource_index/packages
  touch /ws/share/ament_index/resource_index/packages/ur_description
  ln -s /src/ur /ws/share/ur_description
  export AMENT_PREFIX_PATH=/ws:$AMENT_PREFIX_PATH
  xacro /src/ur/urdf/ur.urdf.xacro ur_type:=ur5e name:=ur5e > /out/ur5e.urdf
  xacro /src/tb3/turtlebot3_description/urdf/turtlebot3_burger.urdf > /out/turtlebot3_burger.urdf
'

{
  echo "turtlebot3_burger.urdf: turtlebot3_description/urdf/turtlebot3_burger.urdf of"
  echo "https://github.com/ROBOTIS-GIT/turtlebot3 at commit $TB3, expanded by xacro"
  echo "(fixtures/fetch.sh), under this licence:"
  echo
  git -C "$T/tb3" show "$TB3:LICENSE"
} > "$HERE/LICENSE-turtlebot3.txt"
{
  echo "ur5e.urdf: urdf/ur.urdf.xacro of"
  echo "https://github.com/UniversalRobots/Universal_Robots_ROS2_Description at commit $UR,"
  echo "expanded by xacro with ur_type:=ur5e name:=ur5e (fixtures/fetch.sh), under this"
  echo "licence. The meshes it names are under Universal Robots' own terms and are not here."
  echo
  git -C "$T/ur" show "$UR:LICENSE"
} > "$HERE/LICENSE-ur.txt"
{
  echo "unitree_g1_29dof.urdf: robots/g1_description/g1_29dof.urdf of"
  echo "https://github.com/unitreerobotics/unitree_ros at commit $G1, unchanged, under this"
  echo "licence:"
  echo
  git -C "$T/unitree" show "$G1:LICENSE"
} > "$HERE/LICENSE-unitree.txt"
