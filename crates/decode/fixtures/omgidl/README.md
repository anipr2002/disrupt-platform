# CDR messages written by Cyclone DDS

`generate.py` writes each message with pycdr2 1.0.0, the IDL part of Cyclone DDS's Python
package, and reads it back to write the values it holds: `<case>.bin` is the message with
its encapsulation header, `<case>.json` what pycdr2 reads from it. `schema.idl` declares
the same types as a channel would send them (`omgidl`, root `fixture::<Type>`).

| Case | Encapsulation | What it covers |
|---|---|---|
| `primitives_xcdr1` | `00 01`, XCDR1 | Every primitive, aligned to eight as ROS 2's middleware writes |
| `primitives_xcdr2` | `00 07`, XCDR2 final | The same, aligned to four |
| `reading_xcdr2` | `00 09`, XCDR2 delimited | An appendable struct: delimiter headers before it, before sequences of strings and structs and before an array of structs; optional members behind presence flags; a union |
| `status_xcdr2` | `00 0b`, XCDR2 parameter list | A mutable struct: a member header before each member, with length codes 2 to 7 |
| `default_case_xcdr2` | `00 09` | A union whose discriminator selects its default case |

Regenerate with:

```bash
uv run --no-project --with pycdr2==1.0.0 python -I generate.py .
```

Not covered, because the libraries disagree: a sequence of enums in XCDR2. Cyclone (and
pycdr2) write a delimiter header before it; Foxglove's reader expects none, and this
decoder follows Foxglove. Nor an optional member in XCDR1, which pycdr2 writes behind a
presence flag and DDS-XTypes behind a parameter header.
