"""Random trees, transforms and lookups, answered by tf2 itself, for disrupt-transforms to
replay (`tests/tf2.rs`).

Run in ROS 2 Jazzy's own image, which has tf2 (geometry2 0.36) and nothing of ours:

    docker run --rm -v "$PWD/crates/transforms/fixtures:/work" ros:jazzy-ros-base \
      bash -c 'source /opt/ros/jazzy/setup.bash && python3 -P /work/tf2_cases.py' \
      > crates/transforms/fixtures/tf2_cases.json

Each case is a list of events in the order tf2 saw them: transforms put in (dynamic or
static, in any order, some refused, some giving a frame a new parent or closing a loop),
and lookups with what tf2 answered: the transform and its stamp, or the exception and
what its message says. The seed is fixed, so the file only changes when this does.
"""

import json
import math
import random
import sys

from geometry_msgs.msg import TransformStamped
from rclpy.duration import Duration
from rclpy.time import Time
import tf2_py
from tf2_ros import Buffer

SEED = 20261129
CASES = 40
S = 1_000_000_000


def quaternion(rng):
    while True:
        q = [rng.uniform(-1, 1) for _ in range(4)]
        n = math.sqrt(sum(v * v for v in q))
        if n > 0.1:
            return [v / n for v in q]


def message(parent, child, stamp, t, q):
    m = TransformStamped()
    m.header.frame_id = parent
    m.child_frame_id = child
    m.header.stamp.sec = stamp // S
    m.header.stamp.nanosec = stamp % S
    m.transform.translation.x, m.transform.translation.y, m.transform.translation.z = t
    (
        m.transform.rotation.x,
        m.transform.rotation.y,
        m.transform.rotation.z,
        m.transform.rotation.w,
    ) = q
    return m


def outcome(call):
    """What tf2 answered: the transform, or the exception and what its message says."""
    try:
        r = call()
    except tf2_py.TransformException as e:
        text = str(e)
        kind = type(e).__name__
        if kind == "ExtrapolationException":
            if "into the future" in text:
                kind = "ForwardExtrapolationException"
            elif "into the past" in text:
                kind = "BackwardExtrapolationException"
            else:
                kind = "NoDataForExtrapolationException"
        elif kind == "LookupException" and "loop" in text:
            kind = "Loop"
        elif kind == "TransformException" and "loop" in text:
            kind = "Loop"
        elif kind == "TransformException" and "connection" in text:
            kind = "ConnectivityException"
        # Only an extrapolation's message says anything a replay can check: its times.
        if "Extrapolation" in kind:
            return {"error": kind, "message": text.split("\n")[0][:240]}
        return {"error": kind}
    if isinstance(r, Time):
        return {"stamp": r.nanoseconds}
    t = r.transform.translation
    q = r.transform.rotation
    return {
        "t": [t.x, t.y, t.z],
        "q": [q.x, q.y, q.z, q.w],
        "stamp": r.header.stamp.sec * S + r.header.stamp.nanosec,
    }


def case(rng, index):
    cache_s = rng.choice([10, 10, 2, 5])
    buffer = Buffer(cache_time=Duration(seconds=cache_s))
    count = rng.randint(3, 14)
    names = [f"f{i}" for i in range(count)]
    events = []
    stamps = []
    known = []

    def put(parent, child, stamp, t, q, static):
        events.append(
            {
                "insert": {
                    "parent": parent,
                    "child": child,
                    "stamp": stamp,
                    "t": [None if math.isnan(v) else v for v in t],
                    "q": q,
                    "static": static,
                }
            }
        )
        m = message(parent, child, stamp, t, q)
        if static:
            buffer.set_transform_static(m, "fixture")
        else:
            buffer.set_transform(m, "fixture")
        stamps.append(stamp)
        for name in (parent.lstrip("/"), child.lstrip("/")):
            if name and name not in known and name != "nan_frame":
                known.append(name)

    def random_time():
        choice = rng.random()
        if choice < 0.1 or not stamps:
            return 0
        if choice < 0.35:
            return rng.choice(stamps)
        lo, hi = min(stamps), max(stamps)
        if choice < 0.85:
            return rng.randint(lo, hi)
        return rng.randint(max(1, lo - 2 * S), hi + 2 * S)

    def random_name():
        choice = rng.random()
        if choice < 0.94 and known:
            return rng.choice(known)
        if choice < 0.96:
            return "nowhere"
        if choice < 0.98:
            return "/" + rng.choice(names)
        return ""

    def aim(target, source, time):
        """A lookup aimed at what was just put in, so that a rule broken there shows."""
        target, source = target.lstrip("/"), source.lstrip("/")
        for t in (time, time + rng.randint(1, S // 2)):
            events.append(
                {
                    "lookup": {"target": target, "source": source, "time": t},
                    "tf2": outcome(
                        lambda: buffer.lookup_transform_core(target, source, Time(nanoseconds=t))
                    ),
                }
            )

    def ask():
        kind = rng.random()
        target, source = random_name(), random_name()
        if rng.random() < 0.05:
            source = target
        if kind < 0.8:
            time = random_time()
            events.append(
                {
                    "lookup": {"target": target, "source": source, "time": time},
                    "tf2": outcome(
                        lambda: buffer.lookup_transform_core(
                            target, source, Time(nanoseconds=time)
                        )
                    ),
                }
            )
        elif kind < 0.9:
            events.append(
                {
                    "common": {"target": target, "source": source},
                    "tf2": outcome(lambda: buffer.get_latest_common_time(target, source)),
                }
            )
        else:
            fixed = random_name()
            tt, st = random_time() or 1, random_time() or 1
            events.append(
                {
                    "through": {
                        "target": target,
                        "target_time": tt,
                        "source": source,
                        "source_time": st,
                        "fixed": fixed,
                    },
                    "tf2": outcome(
                        lambda: buffer.lookup_transform_full_core(
                            target, Time(nanoseconds=tt), source, Time(nanoseconds=st), fixed
                        )
                    ),
                }
            )

    # A random forest, built from transforms arriving in a random order.
    pending = []
    parents = {}
    for i in range(1, count):
        if rng.random() < 0.15:
            continue
        parent = names[rng.randrange(i)]
        parents[names[i]] = parent
        if rng.random() < 0.2:
            pending.append((parent, names[i], rng.randint(1, 40) * S // 4, True))
        else:
            for _ in range(rng.choice([1, 2, 3, 4, 6, 8, 12])):
                stamp = rng.randint(1 * S, 30 * S)
                if rng.random() < 0.3:
                    stamp -= stamp % S
                pending.append((parent, names[i], stamp, False))
    rng.shuffle(pending)
    for parent, child, stamp, static in pending:
        put(parent, child, stamp, [rng.uniform(-5, 5) for _ in range(3)], quaternion(rng), static)
        if rng.random() < 0.6:
            ask()
        # Now and then, what tf2 has rules for.
        twist = rng.random()
        if twist < 0.06 and len(parents) > 1:
            # A new parent, from a later time on.
            child = rng.choice(list(parents))
            parent = rng.choice([n for n in names if n != child])
            at = max(stamps) + rng.randint(0, 2 * S)
            put(parent, child, at, [1.0, 2.0, 3.0], quaternion(rng), False)
            aim(rng.choice(known), child, at - rng.randint(0, S))
        elif twist < 0.10:
            # The same stamp again: once identical, once not.
            p, c, st, static = rng.choice(pending)
            if not static:
                q = quaternion(rng)
                put(p, c, st, [0.5, 0.5, 0.5], q, False)
                put(p, c, st, [0.5, 0.5, 0.5], q, False)
                aim(p, c, st)
        elif twist < 0.13:
            # Far older than the window.
            p, c, st, static = rng.choice(pending)
            old = max(1, st - (cache_s + 5) * S)
            put(p, c, old, [9.0, 9.0, 9.0], quaternion(rng), False)
            aim(p, c, old)
        elif twist < 0.15:
            # What tf2 refuses: a frame in itself, no child, no parent, NaN.
            n = rng.choice(names)
            choice = rng.randrange(4)
            if choice == 0:
                put(n, n, S, [0.0, 0.0, 0.0], quaternion(rng), False)
            elif choice == 1:
                put(n, "", S, [0.0, 0.0, 0.0], quaternion(rng), False)
            elif choice == 2:
                put("", n, S, [0.0, 0.0, 0.0], quaternion(rng), False)
            else:
                put(rng.choice(names), "nan_frame", S, [math.nan, 0.0, 0.0], quaternion(rng), False)
        elif twist < 0.17:
            # Names written with a leading slash, which tf2 strips.
            p, c, st, static = rng.choice(pending)
            put("/" + p, "/" + c, st + 1, [0.1, 0.2, 0.3], quaternion(rng), static)
            aim(p, c, st)
        elif twist < 0.19 and len(parents) > 2:
            # A frame turning static, or dynamic again.
            p, c, st, static = rng.choice(pending)
            put(p, c, st, [0.0, 1.0, 0.0], quaternion(rng), not static)
            aim(p, c, st)
    if index % 8 == 7 and len(parents) > 2:
        # A loop: a root given a parent below it.
        child = rng.choice(list(parents))
        top = child
        while top in parents:
            top = parents[top]
        put(child, top, max(stamps), [0.0, 0.0, 1.0], quaternion(rng), False)
    for _ in range(25):
        ask()
    return {"cache_s": cache_s, "events": events}


def main():
    rng = random.Random(SEED)
    cases = [case(rng, i) for i in range(CASES)]
    json.dump(
        {
            "tf2": "geometry2 0.36 (ROS 2 Jazzy), through tf2_ros.Buffer",
            "seed": SEED,
            "cases": cases,
        },
        sys.stdout,
        separators=(",", ":"),
    )


if __name__ == "__main__":
    main()
