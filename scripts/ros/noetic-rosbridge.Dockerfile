# rosbridge on ROS 1 Noetic, on 19091, in a container of its own that joins the master in
# the `noetic` container (compose.yaml), so the fixture node there is reached through it.
# It is a container of its own rather than a change to noetic.Dockerfile so that the
# `noetic` service, which other checkouts start from their own copy of this folder, keeps
# exactly the configuration they expect and is never rebuilt under them.
FROM ros:noetic-ros-base
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ros-noetic-rosbridge-server \
 && rm -rf /var/lib/apt/lists/*
COPY --chmod=755 noetic-rosbridge-start.sh /opt/disrupt/start.sh
EXPOSE 19091
CMD ["/opt/disrupt/start.sh"]
