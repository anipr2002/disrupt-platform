A ROS 2 Jazzy install as `/opt/ros/jazzy` looks to Disrupt's bridge starter
(`disrupt_live::launch`), for `live.spec.ts`: a `setup.bash`, `share/foxglove_bridge`,
and a `ros2` whose `launch` forwards the port it is given to the foxglove_bridge of the
ROS containers (`127.0.0.1:18765`, or `DISRUPT_FAKE_ROS_TARGET`) and says it listens
as foxglove_bridge does. The live suite's engine looks here through `DISRUPT_ROS`.
