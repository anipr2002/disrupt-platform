#!/bin/bash
# Captures the ROS fixtures again from the containers of scripts/ros/ (which must be up:
# `docker compose -f scripts/ros/compose.yaml up -d --wait`), writing only to each
# container's /tmp, then copies them into crates/scene-data/fixtures/ros1 and ros2.
#
#   crates/scene-data/fixtures/capture/run.sh
#
# Then, to check the ROS 2 definitions against those foxglove_bridge sends, run
# `python3 -u ros2.py /tmp/scene-fixtures/ros2 30` in the container as below and, meanwhile,
# `node crates/scene-data/fixtures/capture/bridge_schemas.mjs ws://127.0.0.1:18765 crates/scene-data/fixtures/ros2`.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
compose=(docker compose -f scripts/ros/compose.yaml)
here=crates/scene-data/fixtures/capture
out=crates/scene-data/fixtures

for service in jazzy noetic; do
  "${compose[@]}" exec -T "$service" bash -c 'rm -rf /tmp/scene-capture /tmp/scene-fixtures && mkdir -p /tmp/scene-capture'
  "${compose[@]}" cp "$here/." "$service:/tmp/scene-capture/"
done

# ROS 2: map_msgs/OccupancyGridUpdate built with colcon, in /tmp.
"${compose[@]}" exec -T jazzy bash -c '
  set -e
  source /opt/ros/jazzy/setup.bash
  mkdir -p /tmp/scene-capture/ws/src
  cp -r /tmp/scene-capture/map_msgs/ros2 /tmp/scene-capture/ws/src/map_msgs
  cd /tmp/scene-capture/ws && colcon build --event-handlers console_direct- > /dev/null
  source install/setup.bash
  cd /tmp/scene-capture && python3 -u ros2.py /tmp/scene-fixtures/ros2'

# ROS 1: map_msgs/OccupancyGridUpdate generated with genpy, in /tmp.
"${compose[@]}" exec -T noetic bash -c '
  set -e
  source /opt/ros/noetic/setup.bash
  generate=/opt/ros/noetic/lib/genpy/genmsg_py.py
  package=/tmp/scene-capture/py/map_msgs
  mkdir -p $package/msg
  python3 $generate -p map_msgs -Imap_msgs:/tmp/scene-capture/map_msgs/ros1/msg \
    -Istd_msgs:/opt/ros/noetic/share/std_msgs/msg -o $package/msg \
    /tmp/scene-capture/map_msgs/ros1/msg/OccupancyGridUpdate.msg
  python3 $generate --initpy -p map_msgs -o $package/msg
  touch $package/__init__.py
  cd /tmp/scene-capture && python3 -u ros1.py /tmp/scene-fixtures/ros1'

for pair in jazzy:ros2 noetic:ros1; do
  service=${pair%%:*}
  version=${pair##*:}
  rm -rf "${out:?}/$version"
  "${compose[@]}" cp "$service:/tmp/scene-fixtures/$version" "$out/$version"
  # Kept only to compare with crates/decode/fixtures/*/fixture_pose/schema, which the
  # bridges sent.
  diff "$out/$version/PoseStamped.schema" "crates/decode/fixtures/$version/fixture_pose/schema"
  rm "$out/$version/PoseStamped.schema"
done
