# ROS 2 bags in SQLite recorded from the fixture node

Recorded on 2026-11-29 in the Jazzy container of `scripts/ros/` (`disrupt-ros-jazzy-1`,
rosbag2 0.26.11), from the fixture node's two topics at 10 Hz: `/fixture/greeting`
(`std_msgs/msg/String`, `hello from ros 2`) and `/fixture/pose`
(`geometry_msgs/msg/PoseStamped`, stamp 1 s 2 ns, frame `map`, position (1, 2, 3),
identity orientation). Each is the `.db3` file of the bag folder rosbag2 made, renamed;
the folder's `metadata.yaml` is not needed, since the file holds the same metadata.

| File | How it was made |
|---|---|
| `plain.db3` | `ros2 bag record -s sqlite3 -o fixture /fixture/greeting /fixture/pose`, stopped by `timeout 5` |
| `zstd.db3` | the same with `--compression-mode message --compression-format zstd`: each message's bytes are a zstd frame |

What rosbag2 for Jazzy writes into the file (schema version 4): a `topics` table with
each topic's QoS profiles and type hash; a `message_definitions` table with each type's
`ros2msg` definition and its dependencies; the `messages`, by topic id and receive time
with an index on the time; and a `metadata` table that holds the bag's metadata twice, as
written when recording started (counting nothing) and when it stopped.

Each `*.messages.tsv` is what rosbag2's own reader read from the bag: topic, time in
nanoseconds, type, and the message's bytes in hex, decompressed for `zstd.db3`. It was
made in the container with this script, given the bag's folder:

```python
import binascii, sys
import rosbag2_py

def main(uri):
    reader = rosbag2_py.SequentialCompressionReader() if "zstd" in uri else rosbag2_py.SequentialReader()
    reader.open(rosbag2_py.StorageOptions(uri=uri, storage_id="sqlite3"),
                rosbag2_py.ConverterOptions("", ""))
    types = {t.name: t.type for t in reader.get_all_topics_and_types()}
    while reader.has_next():
        topic, data, t = reader.read_next()
        print("%s\t%d\t%s\t%s" % (topic, t, types[topic], binascii.hexlify(data).decode()))

main(sys.argv[1])
```

`SequentialReader` hands back a compressed bag's messages still compressed; only
`SequentialCompressionReader` decompresses them.
