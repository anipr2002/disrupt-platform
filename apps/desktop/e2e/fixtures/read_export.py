"""What a range exported from a recording holds, against the recording itself, read by
MCAP's own Python reader, for `e2e/live-timeline.spec.ts`.

Prints JSON: for the copy, each topic's count of messages, whether every message (topic,
log time, publish time, bytes) is the original's within the range and in order, each
channel's schema and encoding against the original's, its metadata records' names, its
profile, and its chunks' compressions and whether it has a summary to open by.

Usage: uv run --with mcap==1.6.0 python -I read_export.py original.mcap copy.mcap from_ms to_ms
"""

import json
import sys

from mcap.reader import make_reader

MS = 1_000_000


def main(original_path, copy_path, from_ms, to_ms):
    with open(original_path, "rb") as f:
        original = make_reader(f)
        summary = original.get_summary()
        start = summary.statistics.message_start_time
        low, high = start + int(from_ms) * MS, start + int(to_ms) * MS
        expected = []
        kinds = {}
        for schema, channel, message in original.iter_messages(log_time_order=True):
            kinds[channel.topic] = (schema.name, schema.encoding, channel.message_encoding)
            if low <= message.log_time <= high:
                expected.append(
                    (channel.topic, message.log_time, message.publish_time, message.data)
                )
    with open(copy_path, "rb") as f:
        copy = make_reader(f)
        header = copy.get_header()
        copied = copy.get_summary()
        got = []
        counts = {}
        same_kinds = True
        for schema, channel, message in copy.iter_messages(log_time_order=True):
            got.append(
                (channel.topic, message.log_time, message.publish_time, message.data)
            )
            counts[channel.topic] = counts.get(channel.topic, 0) + 1
            if kinds.get(channel.topic) != (
                schema.name,
                schema.encoding,
                channel.message_encoding,
            ):
                same_kinds = False
        records = [record.name for record in copy.iter_metadata()]
    print(
        json.dumps(
            {
                "counts": counts,
                "messages": len(got),
                "expected": len(expected),
                "same_messages": sorted(got) == sorted(expected),
                "same_kinds": same_kinds,
                "records": records,
                "profile": header.profile,
                "indexed": copied is not None and len(copied.chunk_indexes) > 0,
                "compression": sorted(
                    {chunk.compression for chunk in copied.chunk_indexes}
                )
                if copied
                else [],
            }
        )
    )


if __name__ == "__main__":
    main(*sys.argv[1:5])
