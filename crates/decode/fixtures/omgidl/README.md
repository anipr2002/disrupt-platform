# CDR messages written by Cyclone DDS and Fast DDS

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
decoder follows Foxglove. Nor pycdr2's optional member in XCDR1, which it writes behind a
presence flag, where DDS-XTypes, Fast DDS and Foxglove put a parameter header; Fast DDS's
are below.

## Parameter lists, written by Fast DDS

pycdr2 writes no XCDR1 parameter lists: it writes a mutable type in XCDR1 as if it were
final. `fastcdr.cpp` writes them with Fast-CDR 2.3.8, the serializer of eProsima's Fast DDS,
in the shape fastddsgen 4 gives a type's code (`begin_serialize_type`,
`scdr << MemberId(id) << value`, `end_serialize_type`). `xcdr1.idl` declares the types as a
reader would get them (`omgidl`, root `xcdr1::<Type>`); the writer's own `Settings` and
`Choice` differ from them, as `fastcdr.cpp` says. There is no `.json`: the tests state what
each message holds, from the values `fastcdr.cpp` sets.

| Case | Encapsulation | What it covers |
|---|---|---|
| `optionals_xcdr1` | `00 01`, plain CDR | Optional members of a final struct behind parameter headers: present, absent (a length of 0), past id 0x3f00 (`PID_EXTENDED`); alignment counted from each member's first byte |
| `settings_xcdr1` | `00 03`, PL_CDR | A mutable struct: members in another order, one the reader does not know, two it knows and the writer does not, an optional one left out, one marked must-understand, nested final and mutable structs and sequences of them, the sentinel |
| `settings_xcdr1_be` | `00 02`, PL_CDR | The same, big-endian |
| `holder_xcdr1` | `00 01`, plain CDR | A final struct holding a mutable struct and two mutable unions, one of whose discriminators selects a case the reader's union lacks |

Regenerate with a C++ compiler, CMake and curl (Fast-CDR is downloaded, checked against its
hash and built in a temporary folder):

```bash
./fastcdr.sh .
```
