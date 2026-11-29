"""Writes XCDR1 and XCDR2 messages with Cyclone DDS's own serializer, for the decoder's tests.

pycdr2 is the IDL part of Cyclone DDS's Python package on its own. Each case writes
`<case>.bin` (the message, with its encapsulation header) and `<case>.json` (the message as
pycdr2 reads it back, with the union discriminator as `$discriminator`, as Foxglove names
it). The types match `schema.idl`, which is what a channel would send.

    uv run --no-project --with pycdr2==1.0.0 python -I generate.py <folder>
"""

import json
import sys
from dataclasses import dataclass, fields
from enum import Enum
from pathlib import Path
from typing import Optional, get_type_hints

import pycdr2.annotations as annotate
from pycdr2 import IdlEnum, IdlStruct, IdlUnion
from pycdr2.types import (
    array,
    case,
    default,
    float32,
    float64,
    int8,
    int16,
    int32,
    int64,
    sequence,
    uint8,
    uint16,
    uint32,
    uint64,
)


class Kind(IdlEnum, typename="fixture::Kind"):
    RED = 0
    GREEN = 1
    BLUE = 2


@dataclass
@annotate.final
class Inner(IdlStruct, typename="fixture::Inner"):
    label: str
    value: int32


class Either(IdlUnion, discriminator=int32, typename="fixture::Either"):
    number: case[0, float64]
    text: case[1, str]
    other: default[uint8]


@dataclass
@annotate.final
class Primitives(IdlStruct, typename="fixture::Primitives"):
    flag: bool
    small: int8
    octet_value: uint8
    short_value: int16
    ushort_value: uint16
    long_value: int32
    ulong_value: uint32
    llong_value: int64
    ullong_value: uint64
    float_value: float32
    double_value: float64
    text: str
    kind: Kind


@dataclass
@annotate.appendable
class Reading(IdlStruct, typename="fixture::Reading"):
    stamp: int32
    position: array[float64, 3]
    name: str
    kind: Kind
    samples: sequence[float32]
    tags: sequence[str]
    inners: sequence[Inner]
    pair: array[Inner, 2]
    note: Optional[str]
    missing: Optional[int32]
    big: uint64
    choice: Either


@dataclass
@annotate.mutable
class Status(IdlStruct, typename="fixture::Status"):
    code: uint16
    message: str
    reading: Reading
    flags: sequence[bool]
    raw: sequence[uint8]
    wide: sequence[float64]
    words: sequence[str]
    extra: Optional[float64]
    absent: Optional[str]
    inner: Inner
    count: int64


def plain(value):
    """A value as JSON, the way the decoder shows it."""
    if isinstance(value, IdlUnion):
        return {"$discriminator": value.discriminator, union_member(value): plain(value.value)}
    if isinstance(value, IdlStruct):
        return {f.name: plain(getattr(value, f.name)) for f in fields(value)}
    if isinstance(value, Enum):
        return value.value
    if isinstance(value, (list, tuple)):
        return [plain(v) for v in value]
    return value


def union_member(value):
    """The name of the case a union's discriminator selects."""
    holders = {
        name: hint.__metadata__[0]
        for name, hint in get_type_hints(type(value), include_extras=True).items()
        if hasattr(hint, "__metadata__")
    }
    for name, holder in holders.items():
        if isinstance(holder, case) and value.discriminator in holder.labels:
            return name
    return next(name for name, holder in holders.items() if isinstance(holder, default))


def inner(label, value):
    return Inner(label=label, value=value)


CASES = {
    # Every primitive, XCDR1 as ROS 2's middleware writes it, aligning to eight.
    "primitives_xcdr1": (
        Primitives(
            flag=True, small=-5, octet_value=200, short_value=-300, ushort_value=60000,
            long_value=-70000, ulong_value=4000000000, llong_value=-(2**40),
            ullong_value=2**63 + 5, float_value=1.5, double_value=-2.25, text="héllo",
            kind=Kind.BLUE,
        ),
        False,
    ),
    "primitives_xcdr2": (
        Primitives(
            flag=False, small=7, octet_value=1, short_value=2, ushort_value=3, long_value=4,
            ulong_value=5, llong_value=6, ullong_value=7, float_value=0.5, double_value=0.25,
            text="", kind=Kind.GREEN,
        ),
        True,
    ),
    # Appendable at the top: a delimiter header, sequences of strings and structs and an
    # array of structs behind theirs, optionals behind presence flags, a union.
    "reading_xcdr2": (
        Reading(
            stamp=12, position=[1.0, 2.0, 3.0], name="arm", kind=Kind.RED,
            samples=[0.5, -0.5], tags=["a", "bcd", ""],
            inners=[inner("x", 1), inner("yz", 2)], pair=[inner("p", 3), inner("q", 4)],
            note="noted", missing=None, big=2**64 - 1, choice=Either(text="chosen"),
        ),
        True,
    ),
    # Mutable at the top, every member behind a member header with a length code from 0
    # to 6, an appendable struct and a final one inside.
    "status_xcdr2": (
        Status(
            code=404, message="not found",
            reading=Reading(
                stamp=1, position=[0.0, 0.0, 1.0], name="", kind=Kind.GREEN, samples=[],
                tags=[], inners=[], pair=[inner("", 0), inner("e", -1)], note=None,
                missing=7, big=1, choice=Either(number=2.5),
            ),
            flags=[True, False, True], raw=[1, 2, 255], wide=[1e-9, 1e9], words=["w"],
            extra=0.125, absent=None, inner=inner("in", 9), count=-1,
        ),
        True,
    ),
    "default_case_xcdr2": (
        Reading(
            stamp=0, position=[0.0, 0.0, 0.0], name="d", kind=Kind.BLUE, samples=[1.0],
            tags=["t"], inners=[], pair=[inner("a", 1), inner("b", 2)], note=None,
            missing=None, big=0, choice=Either(discriminator=42, value=9),
        ),
        True,
    ),
}


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for name, (value, version_2) in CASES.items():
        data = value.serialize(use_version_2=version_2)
        back = type(value).deserialize(data)
        assert back == value, name
        (out / f"{name}.bin").write_bytes(data)
        (out / f"{name}.json").write_text(json.dumps(plain(back), indent=2, ensure_ascii=False) + "\n")
        print(name, data[:4].hex(), len(data))


if __name__ == "__main__":
    main()
