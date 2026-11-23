#!/bin/sh
# Makes the link between this computer and the rehearsal robot behave like a network:
#
#   scripts/robot-linux/link.sh <container> wifi   20-40 ms round trip, 1 % loss, 20 Mbit/s
#   scripts/robot-linux/link.sh <container> bad    100 ms round trip, 5 % loss, 20 Mbit/s
#   scripts/robot-linux/link.sh <container> down   every packet lost, both ways
#   scripts/robot-linux/link.sh <container> clear  as the container's network is
#
# Each way gets half the delay and loss: packets leaving the robot are delayed on its
# eth0, packets reaching it on ifb0, to which eth0's ingress is redirected. The
# container needs --cap-add NET_ADMIN.
set -eu
container=$1
profile=$2
case $profile in
  wifi) way="delay 15ms 5ms distribution normal loss 0.5% rate 20mbit" ;;
  bad) way="delay 50ms 10ms distribution normal loss 2.5% rate 20mbit" ;;
  down) way="loss 100%" ;;
  clear) way="" ;;
  *) echo "profile is wifi, bad, down or clear" >&2; exit 2 ;;
esac
docker exec -i "$container" sh -s "$way" <<'INSIDE'
set -eu
way=$1
tc qdisc del dev eth0 root 2>/dev/null || true
tc qdisc del dev eth0 ingress 2>/dev/null || true
ip link del ifb0 2>/dev/null || true
if [ -n "$way" ]; then
ip link add ifb0 type ifb
ip link set ifb0 up
tc qdisc add dev eth0 ingress
tc filter add dev eth0 parent ffff: protocol all u32 match u32 0 0 action mirred egress redirect dev ifb0
tc qdisc add dev eth0 root netem $way
tc qdisc add dev ifb0 root netem $way
fi
# docker exec can take seconds on a busy computer, so say when the change took effect.
echo "link $(date +%H:%M:%S.%3N)"
INSIDE
