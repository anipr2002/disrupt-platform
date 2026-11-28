# ROS 2 Jazzy with foxglove_bridge on 8765 and rosbridge on 9090, beside the fixture
# node. Built by compose.yaml in this folder; see README.md.
FROM ros:jazzy-ros-base
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ros-jazzy-foxglove-bridge ros-jazzy-rosbridge-server ros-jazzy-std-srvs \
 && rm -rf /var/lib/apt/lists/*
COPY fixture_ros2.py /opt/disrupt/fixture.py
COPY count_ros2.py /opt/disrupt/count.py
COPY --chmod=755 jazzy-start.sh /opt/disrupt/start.sh
EXPOSE 8765 8766 9090
CMD ["/opt/disrupt/start.sh"]
