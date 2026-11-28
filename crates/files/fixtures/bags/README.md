# ROS 1 bags recorded from the fixture node

Recorded on 2026-11-29 in the Noetic container of `scripts/ros/` (`disrupt-ros-noetic-1`),
from the fixture node's two topics at 10 Hz: `/fixture/greeting` (`std_msgs/String`,
`hello from ros 1`) and `/fixture/pose` (`geometry_msgs/PoseStamped`, stamp 1 s 2 ns,
frame `map`, position (1, 2, 3), identity orientation). Chunks of 1 KB, so each bag has
several.

| File | How it was made |
|---|---|
| `plain.bag` | `rosbag record -O plain.bag --duration=2 --chunksize=1 /fixture/greeting /fixture/pose` |
| `bz2.bag` | the same with `--bz2` |
| `lz4.bag` | the same with `--lz4` |
| `cut.bag.active` | `/opt/ros/noetic/lib/rosbag/record --chunksize 1 -O cut.bag ...`, killed with `kill -9` after 2.5 s: no index, and its last chunk still open with its records after it |
| `cutlz4.bag.active` | the same with `--lz4`: its open chunk was still in the recorder's memory, so only its header and 7 bytes of what followed reached the file |

`rosbag record` runs `/opt/ros/noetic/lib/rosbag/record`; killing the `rosbag` script
leaves that process recording, so it is the one to kill.

Each `*.messages.tsv` is what ROS's own `rosbag` Python API read from the bag
(`bag.read_messages(raw=True)`): topic, time in nanoseconds, type, and the message's bytes
in hex. For the cut-off bags, it is what `rosbag reindex` made readable: their closed
chunks only. `rosbag reindex` drops the records of `cut.bag.active`'s open chunk, which
this crate reads.

```python
import sys, rosbag, binascii
with rosbag.Bag(sys.argv[1]) as bag:
    for topic, raw, t in bag.read_messages(raw=True):
        print("%s\t%d\t%s\t%s" % (topic, t.to_nsec(), raw[0], binascii.hexlify(raw[1]).decode()))
```
