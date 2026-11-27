"""A Unitree G1 in MuJoCo that answers on the robot's own DDS topics.

Unitree's model of the 29-joint G1 (unitree_mujoco, with its meshes) is simulated at
500 Hz in real time. On DDS domain 0 it publishes ``rt/lowstate`` as the robot does,
takes ``rt/arm_sdk`` for the waist and arms, and serves the ``sport`` (loco) and
``motion_switcher`` calls. So erh/viam-unitree drives it exactly as it drives a G1,
unchanged, and viam-server and Disrupt above it cannot tell the difference except by
what ``firmware.py`` says is a stand-in.

It also renders the head camera's pictures (``head_camera.py``) and serves them as the
``videohub`` service, and casts the head lidar's scans (``lidar.py``).

Run with ``mjpython`` to get MuJoCo's window (macOS needs it for the viewer), or with
``--headless``.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import math
import queue
import signal
import sys
import threading
import time
from pathlib import Path

import mujoco
import numpy as np

import firmware as fw
import head_camera as cam
import lidar

SUPPORT = "disrupt_support"
LIDAR_SITE = "mid360"
SEEN_GROUP = 2
"""The geom group the lidar sees: the floor and the obstacles, never the robot."""

# Things around the robot for the lidar to see: (name, type, position m, half-sizes m, colour).
OBSTACLES = (
    ("crate", "box", (1.6, 0.2, 0.3), (0.3, 0.3, 0.3), (0.62, 0.45, 0.28, 1)),
    ("pillar", "cylinder", (0.4, 1.4, 1.1), (0.15, 1.1, 0), (0.55, 0.55, 0.58, 1)),
    ("table", "box", (-0.3, -1.5, 0.375), (0.6, 0.35, 0.375), (0.35, 0.36, 0.4, 1)),
    ("ball", "sphere", (1.3, -1.1, 0.25), (0.25, 0, 0), (0.85, 0.5, 0.2, 1)),
    ("wall", "box", (-2.6, 0.0, 1.0), (0.05, 3.0, 1.0), (0.7, 0.7, 0.68, 1)),
)
LOWSTATE_TOPIC = "rt/lowstate"
ARM_SDK_TOPIC = "rt/arm_sdk"
MODE_MACHINE = 5
"""What a 29-joint G1 reports as its machine type; erh's driver echoes it back."""


def build_model(scene: Path) -> tuple[mujoco.MjModel, int]:
    """Unitree's scene, with a mocap body welded to the pelvis that stands in for balance."""
    spec = mujoco.MjSpec.from_file(str(scene))
    spec.worldbody.add_body(name=SUPPORT, mocap=True, pos=[0, 0, 0.8])
    for g in spec.worldbody.geoms:
        if g.name == "floor":
            g.group = SEEN_GROUP
    types = {"box": mujoco.mjtGeom.mjGEOM_BOX, "cylinder": mujoco.mjtGeom.mjGEOM_CYLINDER,
             "sphere": mujoco.mjtGeom.mjGEOM_SPHERE}
    for name, kind, pos, size, rgba in OBSTACLES:
        spec.worldbody.add_geom(name=name, type=types[kind], pos=pos, size=size, rgba=rgba, group=SEEN_GROUP)
    torso = next(b for b in spec.bodies if b.name == "torso_link")
    torso.add_site(name=LIDAR_SITE, pos=lidar.MOUNT_POS_M, quat=lidar.MOUNT_QUAT_WXYZ, size=[0.02, 0, 0])
    torso.add_camera(name=cam.NAME, pos=cam.MOUNT_POS_M, quat=cam.quaternion(cam.mujoco_in_torso()), fovy=cam.FOVY_DEG)
    weld = spec.add_equality()
    weld.type = mujoco.mjtEq.mjEQ_WELD
    weld.objtype = mujoco.mjtObj.mjOBJ_BODY
    weld.name1 = "pelvis"
    weld.name2 = SUPPORT
    weld.name = "disrupt_support_weld"
    data = np.zeros(mujoco.mjNEQDATA)
    data[6] = 1.0  # relative pose: pelvis exactly at the support, unrotated
    data[10] = 1.0  # torque scale
    weld.data = data
    model = spec.compile()
    return model, mujoco.mj_name2id(model, mujoco.mjtObj.mjOBJ_EQUALITY, "disrupt_support_weld")


class Robot:
    """The simulated G1: physics, its controller's rules, and what DDS reads and writes."""

    def __init__(self, scene: Path, start: str):
        self.model, self.weld = build_model(scene)
        self.data = mujoco.MjData(self.model)
        m = self.model
        if m.nu != fw.NUM_MOTORS:
            raise SystemExit(f"{scene} has {m.nu} motors, not the G1's {fw.NUM_MOTORS}")
        joints = m.actuator_trnid[:, 0]
        self.qadr = m.jnt_qposadr[joints]
        self.dadr = m.jnt_dofadr[joints]
        self.limit = np.abs(m.actuator_ctrlrange[:, 1])
        self.support_mocap = m.body_mocapid[mujoco.mj_name2id(m, mujoco.mjtObj.mjOBJ_BODY, SUPPORT)]
        self.pelvis = mujoco.mj_name2id(m, mujoco.mjtObj.mjOBJ_BODY, "pelvis")
        self.sensor_imu_quat = self._sensor("imu_quat")
        self.sensor_imu_gyro = self._sensor("imu_gyro")
        self.sensor_imu_acc = self._sensor("imu_acc")
        self.lidar_site = mujoco.mj_name2id(m, mujoco.mjtObj.mjOBJ_SITE, LIDAR_SITE)
        self.lidar_dirs = lidar.ray_directions()
        self.lidar_seen = np.zeros(6, dtype=np.uint8)
        self.lidar_seen[SEEN_GROUP] = 1
        self.lidar_geom = np.zeros(len(self.lidar_dirs), dtype=np.int32)
        self.lidar_dist = np.zeros(len(self.lidar_dirs))
        self.rng = np.random.default_rng()

        self.lock = threading.Lock()
        self.firmware = fw.Firmware(fsm=fw.FSM_START if start == "standing" else fw.FSM_DAMP)
        self.arm_sdk = fw.ArmSdkFrame.released()
        self.arm_sdk_at = -1.0
        self.applied = np.zeros(fw.NUM_MOTORS)

        self.stand_z = self._standing_height()
        self.data.qpos[2] = self.stand_z
        self.data.qpos[self.qadr] = fw.STAND_POSE
        self.support = [0.0, 0.0, 0.0]  # x, y, yaw
        self.rise_from: tuple[np.ndarray, np.ndarray] | None = None
        self.start_pose = fw.STAND_POSE.copy()
        self.held = self.firmware.holds_up()
        self.data.eq_active[self.weld] = 1 if self.held else 0
        self._place_support(self.stand_z, np.array([1.0, 0, 0, 0]))
        if not self.held:
            self.firmware.stand_started = -10.0
        mujoco.mj_forward(self.model, self.data)

    def _sensor(self, name: str) -> slice:
        i = mujoco.mj_name2id(self.model, mujoco.mjtObj.mjOBJ_SENSOR, name)
        a = self.model.sensor_adr[i]
        return slice(a, a + self.model.sensor_dim[i])

    def _standing_height(self) -> float:
        """The pelvis height at which the standing pose's feet just touch the floor."""
        d = mujoco.MjData(self.model)
        d.qpos[self.qadr] = fw.STAND_POSE
        floor = mujoco.mj_name2id(self.model, mujoco.mjtObj.mjOBJ_GEOM, "floor")
        z = 1.2
        while z > 0.3:
            d.qpos[2] = z
            mujoco.mj_forward(self.model, d)
            touching = any(floor in (c.geom1, c.geom2) for c in d.contact[: d.ncon])
            if touching:
                return z + 0.002
            z -= 0.001
        return 0.79

    def _place_support(self, z: float, quat: np.ndarray) -> None:
        x, y, _ = self.support
        self.data.mocap_pos[self.support_mocap] = [x, y, z]
        self.data.mocap_quat[self.support_mocap] = quat

    # --- what DDS calls -------------------------------------------------------

    def on_arm_sdk(self, msg) -> None:
        s = range(fw.ARM_SDK_FIRST, fw.NUM_MOTORS)
        frame = fw.ArmSdkFrame(
            weight=float(msg.motor_cmd[fw.WEIGHT_MOTOR].q),
            q=np.array([msg.motor_cmd[i].q for i in s]),
            dq=np.array([msg.motor_cmd[i].dq for i in s]),
            kp=np.array([msg.motor_cmd[i].kp for i in s]),
            kd=np.array([msg.motor_cmd[i].kd for i in s]),
            tau=np.array([msg.motor_cmd[i].tau for i in s]),
        )
        with self.lock:
            self.arm_sdk = frame
            self.arm_sdk_at = self.data.time

    def arm_sdk_open(self) -> bool:
        return self.arm_sdk.weight > 0 and self.data.time - self.arm_sdk_at < fw.ARM_SDK_HOLD_S

    def on_loco(self, api_id: int, parameter: str) -> tuple[int, str]:
        with self.lock:
            before = self.firmware.fsm
            code, out = self.firmware.call(api_id, parameter, self.data.time, self.arm_sdk_open())
            after = self.firmware.fsm
        if after != before:
            print(f"[g1-sim] state {before} -> {after}", flush=True)
        return code, out

    # --- physics --------------------------------------------------------------

    def step(self) -> None:
        d = self.data
        with self.lock:
            now = d.time
            if now - self.arm_sdk_at >= fw.ARM_SDK_HOLD_S:
                # A client that stops sending loses the arms, as on the robot.
                self.arm_sdk = fw.ArmSdkFrame.released()
            holds = self.firmware.holds_up()
            if holds and not self.held:
                self._begin_standing()
            if not holds and self.held:
                d.eq_active[self.weld] = 0
            self.held = holds
            progress = self.firmware.stand_progress(now)
            own = fw.controller_command(self.firmware.fsm, progress, self.start_pose)
            cmd = fw.blend(own, self.arm_sdk, self.firmware.fsm)
            velocity = self.firmware.current_velocity(now)

        q = d.qpos[self.qadr]
        dq = d.qvel[self.dadr]
        self.applied = cmd.torque(q, dq, self.limit)
        d.ctrl[:] = self.applied
        if self.held:
            self._move_support(progress, velocity)
        mujoco.mj_step(self.model, d)

    def _begin_standing(self) -> None:
        """Weld the support where the pelvis is now, then raise it upright over two seconds."""
        d = self.data
        pos = d.xpos[self.pelvis].copy()
        quat = d.xquat[self.pelvis].copy()
        _, _, yaw = fw.rpy(quat)
        self.support = [float(pos[0]), float(pos[1]), yaw]
        self.rise_from = (pos, quat)
        self.start_pose = d.qpos[self.qadr].copy()
        self._place_support(float(pos[2]), quat)
        d.eq_active[self.weld] = 1

    def _move_support(self, progress: float, v: fw.Velocity) -> None:
        dt = self.model.opt.timestep
        x, y, yaw = fw.move_support(*self.support, v, dt)
        self.support = [x, y, yaw]
        upright = np.array([math.cos(yaw / 2), 0, 0, math.sin(yaw / 2)])
        if self.rise_from is not None and progress < 1:
            t = max(progress, 0.0)
            s = t * t * (3 - 2 * t)
            z0 = float(self.rise_from[0][2])
            z = z0 + (self.stand_z - z0) * s
            quat = _slerp(self.rise_from[1], upright, s)
        else:
            self.rise_from = None
            z, quat = self.stand_z, upright
        self._place_support(z, quat)

    # --- what DDS reads -------------------------------------------------------

    def scan(self) -> np.ndarray:
        """One lidar scan from where the head is now, as points in the lidar's frame."""
        d = self.data
        origin = d.site_xpos[self.lidar_site].copy()
        world_dirs = self.lidar_dirs @ d.site_xmat[self.lidar_site].reshape(3, 3).T
        mujoco.mj_multiRay(self.model, d, origin, world_dirs.reshape(-1), self.lidar_seen, True, -1,
                           self.lidar_geom, self.lidar_dist, None, len(world_dirs), lidar.RANGE_M)
        return lidar.hits_to_points(self.lidar_dirs, self.lidar_dist, self.lidar_geom, self.rng)

    def fill_lowstate(self, msg, tick: int) -> None:
        d = self.data
        msg.tick = tick
        msg.mode_machine = MODE_MACHINE
        quat = d.sensordata[self.sensor_imu_quat]
        msg.imu_state.quaternion = [float(v) for v in quat]
        msg.imu_state.gyroscope = [float(v) for v in d.sensordata[self.sensor_imu_gyro]]
        msg.imu_state.accelerometer = [float(v) for v in d.sensordata[self.sensor_imu_acc]]
        msg.imu_state.rpy = [float(v) for v in fw.rpy(quat)]
        q = d.qpos[self.qadr]
        dq = d.qvel[self.dadr]
        for i in range(fw.NUM_MOTORS):
            m = msg.motor_state[i]
            m.mode = 1
            m.q = float(q[i])
            m.dq = float(dq[i])
            m.tau_est = float(self.applied[i])
            m.temperature = [32, 32]
            m.vol = 52.0


def _slerp(a: np.ndarray, b: np.ndarray, t: float) -> np.ndarray:
    a = a / np.linalg.norm(a)
    b = b / np.linalg.norm(b)
    dot = float(np.dot(a, b))
    if dot < 0:
        b, dot = -b, -dot
    if dot > 0.9995:
        out = a + t * (b - a)
        return out / np.linalg.norm(out)
    theta = math.acos(dot)
    return (math.sin((1 - t) * theta) * a + math.sin(t * theta) * b) / math.sin(theta)


class Latest:
    """The newest JPEG the head camera took, for the videohub service to hand out."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._jpeg: bytes | None = None

    def put(self, jpeg: bytes) -> None:
        with self._lock:
            self._jpeg = jpeg

    def get(self) -> bytes | None:
        with self._lock:
            return self._jpeg


def serve(robot: Robot, interface: str, pictures: Latest) -> object:
    """Open DDS on domain 0 and attach the robot's topics and services."""
    from unitree_sdk2py.core.channel import ChannelFactoryInitialize, ChannelPublisher, ChannelSubscriber
    from unitree_sdk2py.idl.default import unitree_hg_msg_dds__LowState_
    from unitree_sdk2py.idl.unitree_hg.msg.dds_ import LowCmd_, LowState_
    from unitree_sdk2py.rpc.server import Server

    ChannelFactoryInitialize(0, interface)

    class Loco(Server):
        def __init__(self):
            super().__init__("sport")

        def Init(self):
            self._SetApiVersion("1.0.0.0")
            for api in (
                fw.API_GET_FSM_ID, fw.API_GET_FSM_MODE, fw.API_GET_BALANCE_MODE,
                fw.API_GET_SWING_HEIGHT, fw.API_GET_STAND_HEIGHT, fw.API_SET_FSM_ID,
                fw.API_SET_BALANCE_MODE, fw.API_SET_SWING_HEIGHT, fw.API_SET_STAND_HEIGHT,
                fw.API_SET_VELOCITY, fw.API_SET_ARM_TASK, fw.API_SET_SPEED_MODE,
            ):
                self._RegistHandler(api, lambda p, api=api: robot.on_loco(api, p), False)

    class MotionSwitcher(Server):
        def __init__(self):
            super().__init__("motion_switcher")

        def Init(self):
            self._SetApiVersion("1.0.0.1")
            self._RegistHandler(fw.API_MOTION_SWITCHER_CHECK_MODE, lambda _p: (0, fw.motion_switcher_answer()), False)

    class Videohub(Server):
        def __init__(self):
            super().__init__("videohub")
            # unitree_sdk2py starts its set of binary APIs as a dict, which has no add.
            self._Server__apiBinarySet = set()

        def Init(self):
            self._SetApiVersion("1.0.0.1")
            self._RegistBinaryHandler(cam.API_GET_IMAGE_SAMPLE, self.sample, False)

        @staticmethod
        def sample(_parameter):
            jpeg = pictures.get()
            # Before the first picture, an error, as a camera with nothing yet would say.
            return (0, list(jpeg)) if jpeg else (fw.RPC_ERR_NOT_IMPLEMENTED, [])

    services = [Loco(), MotionSwitcher(), Videohub()]
    for s in services:
        s.Init()
        s.Start()

    from unitree_sdk2py.idl.builtin_interfaces.msg.dds_ import Time_
    from unitree_sdk2py.idl.sensor_msgs.msg.dds_ import PointCloud2_, PointField_
    from unitree_sdk2py.idl.std_msgs.msg.dds_ import Header_

    cloud_pub = ChannelPublisher(lidar.TOPIC, PointCloud2_)
    cloud_pub.Init()
    fields = [PointField_(name, offset, lidar.FLOAT32, 1) for name, offset in lidar.FIELDS]

    def publish_cloud(points: np.ndarray, at: float) -> None:
        sec, nanosec = lidar.stamp(at)
        n = len(points)
        cloud_pub.Write(PointCloud2_(
            Header_(Time_(sec, nanosec), lidar.FRAME_ID), 1, n, fields, False,
            lidar.POINT_STEP, lidar.POINT_STEP * n, list(lidar.pack(points)), True,
        ))

    arm = ChannelSubscriber(ARM_SDK_TOPIC, LowCmd_)
    arm.Init(robot.on_arm_sdk, 1)
    pub = ChannelPublisher(LOWSTATE_TOPIC, LowState_)
    pub.Init()
    msg = unitree_hg_msg_dds__LowState_()
    return services, arm, pub, msg, publish_cloud


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--scene", type=Path, required=True, help="unitree_robots/g1/scene_29dof.xml")
    parser.add_argument("--interface", default="lo0", help="network interface DDS uses (lo0 on macOS, lo on Linux)")
    parser.add_argument("--start", choices=["standing", "damp"], default="standing")
    parser.add_argument("--headless", action="store_true", help="no window")
    args = parser.parse_args()

    robot = Robot(args.scene, args.start)
    pictures = Latest()
    _services, _arm, pub, msg, publish_cloud = serve(robot, args.interface, pictures)
    scans: queue.Queue = queue.Queue(maxsize=1)
    poses: queue.Queue = queue.Queue(maxsize=1)

    def take_pictures() -> None:
        # Rendering takes many physics steps, so it runs here, on a copy of where the
        # robot was, with a renderer of its own made on this thread.
        from PIL import Image

        renderer = mujoco.Renderer(robot.model, cam.HEIGHT_PX, cam.WIDTH_PX)
        # The floor's reflection doubles the time a picture takes and tells nothing.
        renderer.scene.flags[mujoco.mjtRndFlag.mjRND_REFLECTION] = 0
        seen = mujoco.MjData(robot.model)
        while True:
            qpos, mocap_pos, mocap_quat = poses.get()
            seen.qpos[:] = qpos
            seen.mocap_pos[:] = mocap_pos
            seen.mocap_quat[:] = mocap_quat
            mujoco.mj_kinematics(robot.model, seen)
            mujoco.mj_camlight(robot.model, seen)
            renderer.update_scene(seen, camera=cam.NAME)
            out = io.BytesIO()
            Image.fromarray(renderer.render()).save(out, format="JPEG", quality=cam.JPEG_QUALITY)
            pictures.put(out.getvalue())

    threading.Thread(target=take_pictures, name="head-camera", daemon=True).start()
    picture_every = max(1, round(1 / (cam.RATE_HZ * robot.model.opt.timestep)))

    def send_scans() -> None:
        # Packing a scan for DDS takes longer than a physics step, so it runs here.
        while True:
            points, at = scans.get()
            publish_cloud(points, at)

    threading.Thread(target=send_scans, name="lidar", daemon=True).start()
    scan_every = max(1, round(1 / (lidar.RATE_HZ * robot.model.opt.timestep)))
    print(f"[g1-sim] G1 ready on DDS domain 0 over {args.interface}, state {robot.firmware.fsm}", flush=True)

    stop = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stop.set())
    signal.signal(signal.SIGINT, lambda *_: stop.set())

    viewer = None
    if not args.headless:
        import mujoco.viewer

        viewer = mujoco.viewer.launch_passive(robot.model, robot.data, show_left_ui=False, show_right_ui=False)
        viewer.cam.lookat[:] = [0, 0, 0.8]
        viewer.cam.distance = 3.0
        viewer.cam.azimuth = 150
        viewer.cam.elevation = -15

    dt = robot.model.opt.timestep
    start = time.perf_counter()
    steps = 0
    next_view = 0.0
    late_warned = 0.0
    while not stop.is_set():
        if viewer is not None and not viewer.is_running():
            break
        with viewer.lock() if viewer is not None else contextlib.nullcontext():
            robot.step()
            robot.fill_lowstate(msg, int(robot.data.time * 1000))
            scan = robot.scan() if steps % scan_every == 0 else None
            pose = (
                (robot.data.qpos.copy(), robot.data.mocap_pos.copy(), robot.data.mocap_quat.copy())
                if steps % picture_every == 0
                else None
            )
        pub.Write(msg)
        if pose is not None:
            with contextlib.suppress(queue.Full):
                poses.put_nowait(pose)
        if scan is not None:
            with contextlib.suppress(queue.Full):
                scans.put_nowait((scan, time.time()))
        steps += 1
        now = time.perf_counter() - start
        if viewer is not None and now >= next_view:
            viewer.sync()
            next_view = now + 1 / 50
        ahead = steps * dt - now
        if ahead > 0:
            time.sleep(ahead)
        elif -ahead > 0.25 and now - late_warned > 10:
            print(f"[g1-sim] running {-ahead * 1000:.0f} ms behind real time", flush=True)
            late_warned = now
    if viewer is not None:
        viewer.close()
    sys.exit(0)


if __name__ == "__main__":
    main()
