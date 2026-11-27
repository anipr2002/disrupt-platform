"""What a Unitree G1's own controller does with what a client sends it, as far as this
simulation stands in for it.

The real G1 runs a closed balance and gait controller on its motion control unit. A
client such as erh/viam-unitree reaches it three ways, and these rules answer each:

- ``rt/arm_sdk``: a LowCmd_ whose motor 29 carries a weight from 0 to 1. The waist and
  both arms (motors 12 to 28) follow the client's targets in proportion to the weight
  and the controller's own the rest of the way. ``blend`` does that.
- ``rt/api/sport/request``: the loco service's calls (read and set the state machine,
  walk at a velocity, gestures). ``Firmware`` answers them.
- ``rt/lowstate``: what every motor measures, published by the simulator itself.

What is a stand-in, not the robot's behaviour: there is no balance or gait policy. A
standing robot is held at the pelvis by a support the simulator moves, and walking
glides the support over the floor while the legs keep their standing pose. Damp and
zero torque take the support away, so the robot falls as a real one would.

No DDS and no MuJoCo here, so the rules can be tested on their own.
"""

from __future__ import annotations

import json
import math
from dataclasses import dataclass, field

import numpy as np

NUM_MOTORS = 29
"""Motors of the 29-joint G1, in rt/lowstate order: legs 0-11, waist 12-14, arms 15-28."""
ARM_SDK_FIRST = 12
"""arm_sdk drives the waist and both arms, motors 12 to 28."""
WEIGHT_MOTOR = 29
"""arm_sdk carries its weight in motor_cmd[29].q, a slot no joint uses."""

FSM_ZERO_TORQUE = 0
FSM_DAMP = 1
FSM_SQUAT = 2
FSM_SIT = 3
FSM_STAND_UP = 4
FSM_START = 200
FSM_LIE_TO_STAND = 702
FSM_SQUAT_TO_STAND = 706
FSM_RUN = 802

STANDING = frozenset({FSM_STAND_UP, FSM_START, FSM_LIE_TO_STAND, FSM_SQUAT_TO_STAND, FSM_RUN})
"""States in which the controller holds the robot up, and in which arm_sdk is obeyed."""
WALKING = frozenset({FSM_START, FSM_RUN})

# Loco API ids, from unitree_sdk2's g1_loco_api.hpp (and erh/viam-unitree's unitree.go).
API_GET_FSM_ID = 7001
API_GET_FSM_MODE = 7002
API_GET_BALANCE_MODE = 7003
API_GET_SWING_HEIGHT = 7004
API_GET_STAND_HEIGHT = 7005
API_SET_FSM_ID = 7101
API_SET_BALANCE_MODE = 7102
API_SET_SWING_HEIGHT = 7103
API_SET_STAND_HEIGHT = 7104
API_SET_VELOCITY = 7105
API_SET_ARM_TASK = 7106
API_SET_SPEED_MODE = 7107
API_MOTION_SWITCHER_CHECK_MODE = 1001

RPC_ERR_NOT_IMPLEMENTED = 3203
"""unitree_sdk2's RPC_ERR_SERVER_API_NOT_IMPL: what a gesture gets, since none is simulated."""
RPC_ERR_BAD_PARAMETER = 3204

ARM_SDK_HOLD_S = 0.1
"""How recently an arm_sdk frame with weight must have come for the controller to treat
arm_sdk as open. While it is open, the firmware ignores state changes (erh's driver
releases arm_sdk before asking for one for that reason)."""

# The standing pose the controller holds: knees a little bent, arms by the sides.
# Values for the legs are those Unitree's own G1 policies stand at (unitree_rl_gym).
STAND_POSE = np.zeros(NUM_MOTORS)
for _side in (0, 6):
    STAND_POSE[_side + 0] = -0.1  # hip pitch
    STAND_POSE[_side + 3] = 0.3  # knee
    STAND_POSE[_side + 4] = -0.2  # ankle pitch
STAND_POSE[16] = 0.2  # left shoulder roll, away from the body
STAND_POSE[23] = -0.2  # right shoulder roll
STAND_POSE[18] = 0.3  # left elbow
STAND_POSE[25] = 0.3  # right elbow

# The controller's own gains while standing. Arms and waist match Unitree's
# g1_arm7_sdk_dds_example (kp 60, kd 1.5), which is also what erh's driver holds with.
STAND_KP = np.array([150.0] * 12 + [200.0] * 3 + [60.0] * 14)
STAND_KD = np.array([4.0] * 12 + [5.0] * 3 + [1.5] * 14)
DAMP_KD = 3.0
"""Damp holds no position, only slows every joint down."""


@dataclass
class ArmSdkFrame:
    """The upper-body part of one rt/arm_sdk LowCmd_, motors 12 to 28."""

    weight: float
    q: np.ndarray
    dq: np.ndarray
    kp: np.ndarray
    kd: np.ndarray
    tau: np.ndarray

    @staticmethod
    def released() -> ArmSdkFrame:
        n = NUM_MOTORS - ARM_SDK_FIRST
        zero = np.zeros(n)
        return ArmSdkFrame(0.0, zero.copy(), zero.copy(), zero.copy(), zero.copy(), zero.copy())


@dataclass
class JointCommand:
    """Per-motor PD targets and feed-forward torque for all 29 motors."""

    q: np.ndarray
    dq: np.ndarray
    kp: np.ndarray
    kd: np.ndarray
    tau: np.ndarray

    def torque(self, q: np.ndarray, dq: np.ndarray, limit: np.ndarray) -> np.ndarray:
        """The torque each motor applies, clipped to what it can give."""
        raw = self.tau + self.kp * (self.q - q) + self.kd * (self.dq - dq)
        return np.clip(raw, -limit, limit)


def controller_command(fsm: int, stand_progress: float, start_pose: np.ndarray) -> JointCommand:
    """What the controller itself asks of every motor in a state.

    ``stand_progress`` runs from 0 to 1 while the robot stands up, moving the joints
    from ``start_pose`` (where they were when standing began) to the standing pose.
    """
    zero = np.zeros(NUM_MOTORS)
    if fsm in STANDING:
        t = min(max(stand_progress, 0.0), 1.0)
        s = t * t * (3 - 2 * t)  # ease in and out
        q = start_pose + (STAND_POSE - start_pose) * s
        return JointCommand(q, zero.copy(), STAND_KP.copy(), STAND_KD.copy(), zero.copy())
    if fsm == FSM_DAMP:
        return JointCommand(zero.copy(), zero.copy(), zero.copy(), np.full(NUM_MOTORS, DAMP_KD), zero.copy())
    return JointCommand(zero.copy(), zero.copy(), zero.copy(), zero.copy(), zero.copy())


def blend(own: JointCommand, frame: ArmSdkFrame, fsm: int) -> JointCommand:
    """Mix arm_sdk's targets into the controller's for the waist and arms.

    At weight 1 arm_sdk owns motors 12 to 28; at 0 the controller does. Outside the
    standing states the controller ignores arm_sdk.
    """
    if fsm not in STANDING:
        return own
    w = min(max(frame.weight, 0.0), 1.0)
    if w == 0.0:
        return own
    out = JointCommand(own.q.copy(), own.dq.copy(), own.kp.copy(), own.kd.copy(), own.tau.copy())
    s = slice(ARM_SDK_FIRST, NUM_MOTORS)
    out.q[s] = (1 - w) * own.q[s] + w * frame.q
    out.dq[s] = (1 - w) * own.dq[s] + w * frame.dq
    out.kp[s] = (1 - w) * own.kp[s] + w * frame.kp
    out.kd[s] = (1 - w) * own.kd[s] + w * frame.kd
    out.tau[s] = (1 - w) * own.tau[s] + w * frame.tau
    return out


def next_state(current: int, requested: int, arm_sdk_open: bool) -> int:
    """The state the controller goes to when asked for ``requested``.

    A request the controller will not make from the current state is ignored and
    answered as if it were made, as the firmware does (erh's driver notes this). The
    transitions follow what erh found on a G1: stand-up (4) from damp, regular mode
    (200) only from stand-up, leaving running mode (802) only through damp; and none
    at all while arm_sdk is open. Squat and sit are not simulated and are ignored.
    """
    if arm_sdk_open:
        return current
    if requested in (FSM_ZERO_TORQUE, FSM_DAMP):
        return requested
    if requested == FSM_STAND_UP:
        return requested if current in (FSM_DAMP, FSM_STAND_UP, FSM_START) else current
    if requested in (FSM_LIE_TO_STAND, FSM_SQUAT_TO_STAND):
        return requested if current == FSM_DAMP else current
    if requested == FSM_START:
        return requested if current in (FSM_STAND_UP, FSM_START, FSM_LIE_TO_STAND, FSM_SQUAT_TO_STAND) else current
    if requested == FSM_RUN:
        return requested if current in (FSM_START, FSM_RUN) else current
    return current


@dataclass
class Velocity:
    """A walking command: metres a second forward and left, radians a second turning."""

    forward: float = 0.0
    left: float = 0.0
    yaw: float = 0.0
    until: float = 0.0
    """Simulation time at which the command runs out."""


@dataclass
class Firmware:
    """The loco and motion switcher services' state, and their answers to calls."""

    fsm: int = FSM_START
    balance_mode: int = 0
    swing_height: float = 0.08
    stand_height: float = 0.0
    speed_mode: int = 0
    velocity: Velocity = field(default_factory=Velocity)
    stand_started: float = 0.0
    """Simulation time at which the robot last began standing up."""
    gestures_refused: int = 0

    def call(self, api_id: int, parameter: str, now: float, arm_sdk_open: bool) -> tuple[int, str]:
        """Answer one loco call: a status code and the JSON the client parses."""
        if api_id == API_GET_FSM_ID:
            return 0, _data(self.fsm)
        if api_id == API_GET_FSM_MODE:
            # 0 standing still, 1 walking: the mode within the state, as the robot reports it.
            walking = self.fsm in WALKING and self.velocity.until > now
            return 0, _data(1 if walking else 0)
        if api_id == API_GET_BALANCE_MODE:
            return 0, _data(self.balance_mode)
        if api_id == API_GET_SWING_HEIGHT:
            return 0, _data(self.swing_height)
        if api_id == API_GET_STAND_HEIGHT:
            return 0, _data(self.stand_height)
        params = _parse(parameter)
        if params is None:
            return RPC_ERR_BAD_PARAMETER, ""
        if api_id == API_SET_FSM_ID:
            requested = int(params.get("data", -1))
            new = next_state(self.fsm, requested, arm_sdk_open)
            if new in STANDING and self.fsm not in STANDING:
                self.stand_started = now
            if new not in WALKING:
                self.velocity = Velocity()
            self.fsm = new
            return 0, ""
        if api_id == API_SET_BALANCE_MODE:
            self.balance_mode = int(params.get("data", 0))
            return 0, ""
        if api_id == API_SET_SWING_HEIGHT:
            self.swing_height = float(params.get("data", self.swing_height))
            return 0, ""
        if api_id == API_SET_STAND_HEIGHT:
            self.stand_height = float(params.get("data", self.stand_height))
            return 0, ""
        if api_id == API_SET_SPEED_MODE:
            self.speed_mode = int(params.get("data", 0))
            return 0, ""
        if api_id == API_SET_VELOCITY:
            return self._set_velocity(params, now, arm_sdk_open)
        if api_id == API_SET_ARM_TASK:
            self.gestures_refused += 1
            return RPC_ERR_NOT_IMPLEMENTED, ""
        return RPC_ERR_NOT_IMPLEMENTED, ""

    def _set_velocity(self, params: dict, now: float, arm_sdk_open: bool) -> tuple[int, str]:
        v = params.get("velocity")
        if not isinstance(v, list) or len(v) != 3:
            return RPC_ERR_BAD_PARAMETER, ""
        if self.fsm not in WALKING:
            return 0, ""
        if self.fsm == FSM_RUN and arm_sdk_open:
            # erh: running mode ignores Move commands while arm_sdk holds the arms.
            return 0, ""
        duration = float(params.get("duration", 1.0))
        # The G1 reads the array as [lateral, forward, yaw], whatever the SDK's names
        # say; erh's driver sends it that way after finding so on a robot.
        self.velocity = Velocity(forward=float(v[1]), left=float(v[0]), yaw=float(v[2]), until=now + duration)
        return 0, ""

    def stand_progress(self, now: float, seconds: float = 2.0) -> float:
        return (now - self.stand_started) / seconds

    def holds_up(self) -> bool:
        return self.fsm in STANDING

    def current_velocity(self, now: float) -> Velocity:
        if self.fsm not in WALKING or self.velocity.until <= now:
            return Velocity()
        return self.velocity


def motion_switcher_answer() -> str:
    """What the motion_switcher service says is running: the normal sport controller."""
    return json.dumps({"form": "0", "name": "ai"})


def move_support(x: float, y: float, yaw: float, v: Velocity, dt: float) -> tuple[float, float, float]:
    """Glide the pelvis support by a walking command for one step, in the robot's own heading."""
    c, s = math.cos(yaw), math.sin(yaw)
    x += (v.forward * c - v.left * s) * dt
    y += (v.forward * s + v.left * c) * dt
    yaw += v.yaw * dt
    return x, y, yaw


def tilt(quat_wxyz: np.ndarray) -> float:
    """How far the pelvis is tipped from upright, in radians."""
    w, x, y, z = quat_wxyz
    up_z = 1 - 2 * (x * x + y * y)
    return math.acos(max(-1.0, min(1.0, up_z)))


def rpy(quat_wxyz: np.ndarray) -> tuple[float, float, float]:
    """Roll, pitch and yaw of a unit quaternion, as the G1's IMU reports them."""
    w, x, y, z = quat_wxyz
    roll = math.atan2(2 * (w * x + y * z), 1 - 2 * (x * x + y * y))
    pitch = math.asin(max(-1.0, min(1.0, 2 * (w * y - z * x))))
    yaw = math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z))
    return roll, pitch, yaw


def _data(value: float | int) -> str:
    return json.dumps({"data": value})


def _parse(parameter: str) -> dict | None:
    if not parameter:
        return {}
    try:
        out = json.loads(parameter)
    except json.JSONDecodeError:
        return None
    return out if isinstance(out, dict) else None
