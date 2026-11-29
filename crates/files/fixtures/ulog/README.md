# PX4 ULog files from pyulog's tests

`sample_log_small.ulg` and `sample_appended_multiple.ulg` are pyulog's own test files,
taken unchanged on 2026-11-29 from <https://github.com/PX4/pyulog/tree/739c171fbda6bb8e14c2f68fd481127110ae98c5/test>
(commit `739c171fbda6bb8e14c2f68fd481127110ae98c5`). pyulog is © 2016 PX4 Pro Drone
Autopilot under the BSD 3-Clause licence, which is in `LICENSE.md` beside them.

| File | What it holds |
|---|---|
| `sample_log_small.ulg` | 922 kB of a flight: 70 subscriptions, among them three instances of `sensor_accel` and nested formats (`position_setpoint_triplet` holds three `position_setpoint`s), padding in the middle of `telemetry_status`, a dropout, and three strings logged at info |
| `sample_appended_multiple.ulg` | 487 kB, with data appended three times after the log stopped (offsets 434,369, 451,825 and 469,281), and one warning logged |

Each `*.pyulog.tsv` is what pyulog 1.4.0 (with numpy 2.5.5) read from the file, made with
the script below: for each subscription, its count and the times of its first and last
samples; every field of its first and last samples, by pyulog's names (`q[0]`,
`current.lat`), floats as the shortest decimal that reads back to the same value; and the
strings logged, with their time, level (an ASCII digit, `54` for info) and text.

```python
import sys
import numpy as np
from pyulog import ULog

u = ULog(sys.argv[1])
out = []
for d in sorted(u.data_list, key=lambda d: (d.name, d.multi_id)):
    t = d.data["timestamp"]
    out.append(f"count\t{d.name}\t{d.multi_id}\t{len(t)}\t{int(t[0])}\t{int(t[-1])}")
    for which, i in (("first", 0), ("last", len(t) - 1)):
        for field in sorted(d.data):
            v = d.data[field][i]
            text = repr(float(v)) if isinstance(v, np.floating) else str(int(v))
            out.append(f"value\t{d.name}\t{d.multi_id}\t{which}\t{field}\t{text}")
for m in u.logged_messages:
    out.append(f"log\t{m.timestamp}\t{m.log_level}\t{m.message}")
print("\n".join(out))
```

Run as `uv run --no-project --with pyulog python -I values.py sample_log_small.ulg`.
