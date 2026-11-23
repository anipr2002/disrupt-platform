# A robot's Linux computer, for rehearsing Disrupt against a machine on the network.
# Build context: this folder, once viam-server and the module are copied into `bin/`
# (see "Measured over a link like Wi-Fi" in docs/robot-setup.md).
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates iproute2 iptables procps \
 && rm -rf /var/lib/apt/lists/*
COPY bin/viam-server /usr/local/bin/viam-server
COPY bin/disrupt-robot /opt/disrupt/disrupt-robot
COPY robot.json /etc/viam/robot.json
EXPOSE 8080
CMD ["/usr/local/bin/viam-server", "-config", "/etc/viam/robot.json", "-log-file", "/var/log/viam-server.log"]
