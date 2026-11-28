# ROS 1 Noetic with foxglove_bridge on 8765, beside the fixture node. Built by
# compose.yaml in this folder; see README.md.
FROM ros:noetic-ros-base
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ros-noetic-foxglove-bridge ros-noetic-std-srvs \
 && rm -rf /var/lib/apt/lists/*
COPY fixture_ros1.py /opt/disrupt/fixture.py
COPY count_ros1.py /opt/disrupt/count.py
COPY --chmod=755 noetic-start.sh /opt/disrupt/start.sh
EXPOSE 8765
CMD ["/opt/disrupt/start.sh"]
