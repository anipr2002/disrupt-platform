"""The messages the fixtures hold, the same in ROS 1 and ROS 2.

`messages(m, time, duration)` builds them from the message classes in `m` (a namespace
holding Header, Marker and the rest, from rospy's or rclpy's generated modules), with
`time(sec, nsec)` and `duration(sec, nsec)` making that ROS's times. The tests in
`crates/scene-data` check what they read against the numbers written here, so change
both together. Every value is chosen to be exact in float32 where it can be.
"""

import math
import struct

STAMP = (1_700_000_000, 500)
NAN = float("nan")
INF = float("inf")


def quaternion_z(m, degrees):
    """A turn about z."""
    half = math.radians(degrees) / 2
    return m.Quaternion(x=0.0, y=0.0, z=math.sin(half), w=math.cos(half))


def pose(m, x, y, z, degrees=0.0):
    return m.Pose(position=m.Point(x=float(x), y=float(y), z=float(z)), orientation=quaternion_z(m, degrees))


def colour(m, r, g, b, a=1.0):
    return m.ColorRGBA(r=float(r), g=float(g), b=float(b), a=float(a))


def point(m, x, y, z):
    return m.Point(x=float(x), y=float(y), z=float(z))


def packed_rgb(rgb):
    """A colour packed as PCL packs it, `0x00RRGGBB` in the bits of a float32."""
    return struct.unpack("<f", struct.pack("<I", rgb))[0]


# The scan: nine rays from -0.5 rad, 0.25 rad apart, between 0.5 m and 8 m.
SCAN_RANGES = [1.0, 2.0, 0.25, 8.0, INF, NAN, 3.0, 7.5, 4.0]
SCAN_INTENSITIES = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0]

# The cloud: x, y, z, intensity (float32), rgb (packed in a float32), ring (uint16) and two
# bytes of padding, 24 bytes a point. The third point has a NaN x and the fourth an
# infinite y.
CLOUD_POINTS = [
    (1.0, 2.0, 3.0, 0.5, 0xFF0000, 0),
    (-1.0, 0.5, 2.0, 1.5, 0x00FF00, 1),
    (NAN, 0.0, 0.0, 2.5, 0x0000FF, 2),
    (0.0, INF, 0.0, 3.5, 0x808080, 3),
    (4.0, 5.0, 6.0, 4.5, 0x112233, 4),
    (0.25, -0.25, 0.0, 5.5, 0xFFFFFF, 5),
]

# An organised cloud, two rows of three: x, y, z (float32) and rgba (uint32,
# 0xAARRGGBB), 16 bytes a point, and 8 bytes of 0xEE ending each row.
ORGANIZED_ROWS = [
    [(0.0, 0.0, 1.0, 0xFF102030), (1.0, 0.0, 1.0, 0x80405060), (2.0, 0.0, 1.0, 0x00708090)],
    [(0.0, 1.0, 1.0, 0xFFA0B0C0), (NAN, 1.0, 1.0, 0xFFD0E0F0), (2.0, 1.0, 1.0, 0x7F010203)],
]

# A big-endian cloud: x, y, z (float32) and intensity (uint16), then two bytes of padding.
BIG_ENDIAN_POINTS = [(1.5, -2.5, 0.5, 1000), (3.0, 4.0, 5.0, 2000), (-1.0, -1.0, -1.0, 65535)]

# Separate colour fields: x, y, z (float32), red, green, blue, alpha (uint8).
RGBA_FIELD_POINTS = [(0.0, 0.0, 0.0, 255, 0, 0, 255), (1.0, 0.0, 0.0, 0, 255, 0, 128), (0.0, 1.0, 0.0, 0, 0, 255, 0)]

# The map: 5 cells across and 4 down, 0.5 m each, its corner at (-1, -2), turned 90°.
GRID_WIDTH = 5
GRID_HEIGHT = 4
GRID_DATA = [
    -1, 0, 50, 100, 101,
    -2, 10, 20, 30, 40,
    0, 0, 0, 0, 0,
    99, 98, 1, -1, 127,
]
# What updates it: a 2 × 2 patch from cell (1, 1).
UPDATE_X, UPDATE_Y, UPDATE_WIDTH, UPDATE_HEIGHT = 1, 1, 2, 2
UPDATE_DATA = [100, 100, 0, -1]

PATH = [(0.0, 0.0, 0.0, 0.0), (1.0, 0.0, 0.0, 45.0), (1.0, 1.0, 0.0, 90.0), (2.0, 1.0, 0.0, 180.0)]
POSES = [(1.0, 0.0, 0.0, 0.0), (0.0, 1.0, 0.0, 90.0), (-1.0, -1.0, 0.5, -90.0)]
POLYGON = [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.25)]


def fields(m, spec):
    return [m.PointField(name=name, offset=offset, datatype=datatype, count=1) for name, offset, datatype in spec]


# sensor_msgs/PointField
INT8, UINT8, INT16, UINT16, INT32, UINT32, FLOAT32, FLOAT64 = range(1, 9)


def header(m, time, frame, stamp=STAMP):
    return m.Header(stamp=time(*stamp), frame_id=frame)


def marker(m, time, duration, **fields):
    defaults = dict(
        header=header(m, time, "map"),
        ns="shapes",
        id=0,
        type=1,
        action=0,
        pose=pose(m, 0, 0, 0),
        scale=m.Vector3(x=1.0, y=1.0, z=1.0),
        color=colour(m, 1, 1, 1),
        lifetime=duration(0, 0),
        frame_locked=False,
        points=[],
        colors=[],
        text="",
        mesh_resource="",
        mesh_use_embedded_materials=False,
    )
    defaults.update(fields)
    return m.Marker(**defaults)


def vector(m, x, y, z):
    return m.Vector3(x=float(x), y=float(y), z=float(z))


def markers_first(m, time, duration):
    """One marker of every type."""
    mk = lambda **f: marker(m, time, duration, **f)
    return [
        mk(id=0, type=0, pose=pose(m, 1, 0, 0), scale=vector(m, 2, 0.25, 0.5), color=colour(m, 1, 0, 0)),
        mk(id=1, type=0, points=[point(m, 0, 0, 0), point(m, 0, 0, 1)], scale=vector(m, 0.125, 0.25, 0), color=colour(m, 0, 1, 0)),
        mk(id=2, type=1, pose=pose(m, 0, 1, 0, 90), scale=vector(m, 1, 2, 3), color=colour(m, 0, 0, 1, 0.5)),
        mk(id=3, type=2, pose=pose(m, 0, 0, 2), scale=vector(m, 0.5, 0.5, 0.5), color=colour(m, 1, 1, 0), lifetime=duration(1, 500_000_000)),
        mk(id=4, type=3, pose=pose(m, 2, 2, 0), scale=vector(m, 0.25, 0.25, 1), color=colour(m, 0, 1, 1), frame_locked=True),
        mk(ns="lines", id=5, type=4, points=[point(m, 0, 0, 0), point(m, 1, 0, 0), point(m, 1, 1, 0)],
           colors=[colour(m, 1, 0, 0), colour(m, 0, 1, 0), colour(m, 0, 0, 1)], scale=vector(m, 0.0625, 0, 0)),
        mk(ns="lines", id=6, type=5, points=[point(m, 0, 0, 0), point(m, 0, 0, 1), point(m, 1, 0, 0), point(m, 1, 0, 1)],
           scale=vector(m, 0.125, 0, 0)),
        mk(id=7, type=6, points=[point(m, 0, 0, 0), point(m, 1, 1, 1)], scale=vector(m, 0.25, 0.25, 0.25),
           colors=[colour(m, 1, 0, 0), colour(m, 0, 0, 1, 0.5)]),
        mk(id=8, type=7, points=[point(m, 0, 0, 0), point(m, 0.5, 0, 0), point(m, 1, 0, 0)], scale=vector(m, 0.125, 0.125, 0.125),
           color=colour(m, 0.5, 0.5, 0.5)),
        mk(id=9, type=8, points=[point(m, 0, 0, 0), point(m, 0, 1, 0), point(m, 0, 2, 0)], scale=vector(m, 0.0625, 0.03125, 0),
           colors=[colour(m, 1, 0, 0), colour(m, 0, 1, 0), colour(m, 0, 0, 1)]),
        mk(id=10, type=9, pose=pose(m, 0, 0, 3), scale=vector(m, 0, 0, 0.25), text="hello", color=colour(m, 1, 1, 1)),
        mk(id=11, type=10, mesh_resource="package://robot/meshes/base.dae", mesh_use_embedded_materials=True,
           color=colour(m, 0, 0, 0, 0)),
        mk(id=12, type=11, points=[point(m, 0, 0, 0), point(m, 1, 0, 0), point(m, 0, 1, 0),
                                  point(m, 0, 0, 1), point(m, 1, 0, 1), point(m, 0, 1, 1)],
           colors=[colour(m, 1, 0, 0), colour(m, 0, 1, 0)], color=colour(m, 1, 1, 1, 0.5)),
        mk(id=13, type=11, points=[point(m, 0, 0, 0), point(m, 1, 0, 0), point(m, 0, 1, 0)],
           colors=[colour(m, 1, 0, 0), colour(m, 0, 1, 0), colour(m, 0, 0, 1)], scale=vector(m, 2, 2, 2)),
    ]


def markers_second(m, time, duration):
    """A deletion, a change of scale and a change of type."""
    mk = lambda **f: marker(m, time, duration, **f)
    return [
        mk(id=0, action=2),
        mk(id=2, type=1, pose=pose(m, 0, 1, 0, 90), scale=vector(m, 3, 2, 1), color=colour(m, 0, 0, 1, 0.5)),
        mk(id=3, type=1, pose=pose(m, 0, 0, 2), scale=vector(m, 0.5, 0.5, 0.5), color=colour(m, 1, 1, 0)),
    ]


def markers_third(m, time, duration):
    """Every marker in `lines` deleted."""
    return [marker(m, time, duration, ns="lines", action=3)]


def markers_fourth(m, time, duration):
    """Everything deleted, then one marker added in the same array."""
    mk = lambda **f: marker(m, time, duration, **f)
    return [mk(ns="", action=3), mk(ns="after", id=0, type=1, scale=vector(m, 0.5, 0.5, 0.5))]


def pack(fmt, rows):
    return b"".join(struct.pack(fmt, *row) for row in rows)


def messages(m, time, duration):
    """Each topic's name, message class and messages, in the order they are published."""
    out = {}

    out["scan"] = (m.LaserScan, [m.LaserScan(
        header=header(m, time, "laser"),
        angle_min=-0.5, angle_max=1.5, angle_increment=0.25, time_increment=0.0, scan_time=0.1,
        range_min=0.5, range_max=8.0, ranges=SCAN_RANGES, intensities=SCAN_INTENSITIES)])

    cloud_data = pack("<fffffHxx", [(x, y, z, i, packed_rgb(c), r) for x, y, z, i, c, r in CLOUD_POINTS])
    out["cloud"] = (m.PointCloud2, [m.PointCloud2(
        header=header(m, time, "lidar"), height=1, width=len(CLOUD_POINTS),
        fields=fields(m, [("x", 0, FLOAT32), ("y", 4, FLOAT32), ("z", 8, FLOAT32), ("intensity", 12, FLOAT32),
                          ("rgb", 16, FLOAT32), ("ring", 20, UINT16)]),
        is_bigendian=False, point_step=24, row_step=24 * len(CLOUD_POINTS), data=cloud_data, is_dense=False)])

    organized = b"".join(pack("<fffI", row) + b"\xee" * 8 for row in ORGANIZED_ROWS)
    out["cloud_organized"] = (m.PointCloud2, [m.PointCloud2(
        header=header(m, time, "camera"), height=2, width=3,
        fields=fields(m, [("x", 0, FLOAT32), ("y", 4, FLOAT32), ("z", 8, FLOAT32), ("rgba", 12, UINT32)]),
        is_bigendian=False, point_step=16, row_step=16 * 3 + 8, data=organized, is_dense=False)])

    out["cloud_big_endian"] = (m.PointCloud2, [m.PointCloud2(
        header=header(m, time, "radar"), height=1, width=len(BIG_ENDIAN_POINTS),
        fields=fields(m, [("x", 0, FLOAT32), ("y", 4, FLOAT32), ("z", 8, FLOAT32), ("intensity", 12, UINT16)]),
        is_bigendian=True, point_step=16, row_step=16 * len(BIG_ENDIAN_POINTS),
        data=pack(">fffHxx", BIG_ENDIAN_POINTS), is_dense=True)])

    out["cloud_rgba_fields"] = (m.PointCloud2, [m.PointCloud2(
        header=header(m, time, "camera"), height=1, width=len(RGBA_FIELD_POINTS),
        fields=fields(m, [("x", 0, FLOAT32), ("y", 4, FLOAT32), ("z", 8, FLOAT32), ("red", 12, UINT8),
                          ("green", 13, UINT8), ("blue", 14, UINT8), ("alpha", 15, UINT8)]),
        is_bigendian=False, point_step=16, row_step=16 * len(RGBA_FIELD_POINTS),
        data=pack("<fffBBBB", RGBA_FIELD_POINTS), is_dense=True)])

    out["markers"] = (m.MarkerArray, [
        m.MarkerArray(markers=build(m, time, duration))
        for build in (markers_first, markers_second, markers_third, markers_fourth)
    ])

    out["marker"] = (m.Marker, [marker(m, time, duration, header=header(m, time, "base_link"), ns="", id=7, type=0,
                                       scale=vector(m, 1, 0.125, 0.125), color=colour(m, 1, 0.5, 0, 1),
                                       lifetime=duration(2, 0), frame_locked=True)])

    out["grid"] = (m.OccupancyGrid, [m.OccupancyGrid(
        header=header(m, time, "map"),
        info=m.MapMetaData(map_load_time=time(1, 2), resolution=0.5, width=GRID_WIDTH, height=GRID_HEIGHT,
                           origin=pose(m, -1, -2, 0, 90)),
        data=GRID_DATA)])

    if hasattr(m, "OccupancyGridUpdate"):
        out["grid_update"] = (m.OccupancyGridUpdate, [m.OccupancyGridUpdate(
            header=header(m, time, "map"), x=UPDATE_X, y=UPDATE_Y, width=UPDATE_WIDTH, height=UPDATE_HEIGHT,
            data=UPDATE_DATA)])

    out["path"] = (m.Path, [m.Path(
        header=header(m, time, "odom"),
        poses=[m.PoseStamped(header=header(m, time, "odom"), pose=pose(m, x, y, z, yaw)) for x, y, z, yaw in PATH])])

    out["pose"] = (m.PoseStamped, [m.PoseStamped(header=header(m, time, "base_link"), pose=pose(m, 1, 2, 3, 90))])

    out["poses"] = (m.PoseArray, [m.PoseArray(
        header=header(m, time, "map"), poses=[pose(m, x, y, z, yaw) for x, y, z, yaw in POSES])])

    out["polygon"] = (m.PolygonStamped, [m.PolygonStamped(
        header=header(m, time, "map"),
        polygon=m.Polygon(points=[m.Point32(x=x, y=y, z=z) for x, y, z in POLYGON]))])

    return out
