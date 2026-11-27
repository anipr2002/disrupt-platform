"""Tests of the simulated G1 controller's rules. Run from scripts/g1-sim with
``../../target/g1-sim/venv/bin/python -m unittest``."""

import json
import math
import unittest

import numpy as np

import firmware as fw


def frame(weight: float, q: float = 0.5, kp: float = 80.0) -> fw.ArmSdkFrame:
    n = fw.NUM_MOTORS - fw.ARM_SDK_FIRST
    return fw.ArmSdkFrame(weight, np.full(n, q), np.zeros(n), np.full(n, kp), np.full(n, 2.0), np.full(n, 1.0))


class BlendTest(unittest.TestCase):
    def setUp(self):
        self.own = fw.controller_command(fw.FSM_START, 1.0, fw.STAND_POSE)

    def test_blend_should_leave_controller_targets_at_zero_weight(self):
        out = fw.blend(self.own, frame(0.0), fw.FSM_START)
        np.testing.assert_array_equal(out.q, self.own.q)

    def test_blend_should_give_arm_sdk_the_waist_and_arms_at_full_weight(self):
        out = fw.blend(self.own, frame(1.0), fw.FSM_START)
        np.testing.assert_allclose(out.q[fw.ARM_SDK_FIRST :], 0.5)
        np.testing.assert_allclose(out.kp[fw.ARM_SDK_FIRST :], 80.0)
        np.testing.assert_allclose(out.tau[fw.ARM_SDK_FIRST :], 1.0)

    def test_blend_should_never_touch_the_legs(self):
        out = fw.blend(self.own, frame(1.0), fw.FSM_START)
        np.testing.assert_array_equal(out.q[: fw.ARM_SDK_FIRST], self.own.q[: fw.ARM_SDK_FIRST])
        np.testing.assert_array_equal(out.kp[: fw.ARM_SDK_FIRST], self.own.kp[: fw.ARM_SDK_FIRST])

    def test_blend_should_mix_in_proportion_to_weight(self):
        out = fw.blend(self.own, frame(0.25), fw.FSM_START)
        i = fw.ARM_SDK_FIRST + 4  # left shoulder roll, 0.2 rad standing
        self.assertAlmostEqual(out.q[i], 0.75 * 0.2 + 0.25 * 0.5)

    def test_blend_should_clamp_weight_above_one(self):
        out = fw.blend(self.own, frame(3.0), fw.FSM_START)
        np.testing.assert_allclose(out.q[fw.ARM_SDK_FIRST :], 0.5)

    def test_blend_should_ignore_arm_sdk_while_damped(self):
        own = fw.controller_command(fw.FSM_DAMP, 0.0, fw.STAND_POSE)
        out = fw.blend(own, frame(1.0), fw.FSM_DAMP)
        np.testing.assert_array_equal(out.kp, 0.0)


class ControllerTest(unittest.TestCase):
    def test_zero_torque_should_command_no_torque_at_all(self):
        cmd = fw.controller_command(fw.FSM_ZERO_TORQUE, 0.0, fw.STAND_POSE)
        tau = cmd.torque(np.ones(fw.NUM_MOTORS), np.ones(fw.NUM_MOTORS), np.full(fw.NUM_MOTORS, 100.0))
        np.testing.assert_array_equal(tau, 0.0)

    def test_damp_should_only_resist_velocity(self):
        cmd = fw.controller_command(fw.FSM_DAMP, 0.0, fw.STAND_POSE)
        tau = cmd.torque(np.ones(fw.NUM_MOTORS), np.full(fw.NUM_MOTORS, 2.0), np.full(fw.NUM_MOTORS, 100.0))
        np.testing.assert_allclose(tau, -2.0 * fw.DAMP_KD)

    def test_standing_up_should_start_from_where_the_joints_were(self):
        start = np.full(fw.NUM_MOTORS, 1.0)
        cmd = fw.controller_command(fw.FSM_STAND_UP, 0.0, start)
        np.testing.assert_allclose(cmd.q, start)

    def test_standing_up_should_end_at_the_standing_pose(self):
        cmd = fw.controller_command(fw.FSM_STAND_UP, 1.5, np.full(fw.NUM_MOTORS, 1.0))
        np.testing.assert_allclose(cmd.q, fw.STAND_POSE)

    def test_torque_should_be_clipped_to_what_the_motor_gives(self):
        cmd = fw.controller_command(fw.FSM_START, 1.0, fw.STAND_POSE)
        tau = cmd.torque(fw.STAND_POSE + 10, np.zeros(fw.NUM_MOTORS), np.full(fw.NUM_MOTORS, 5.0))
        np.testing.assert_allclose(tau, -5.0)


class StateTest(unittest.TestCase):
    def test_damp_should_be_reachable_from_any_state(self):
        for s in (fw.FSM_ZERO_TORQUE, fw.FSM_STAND_UP, fw.FSM_START, fw.FSM_RUN):
            self.assertEqual(fw.next_state(s, fw.FSM_DAMP, False), fw.FSM_DAMP)

    def test_stand_up_should_be_refused_from_zero_torque(self):
        self.assertEqual(fw.next_state(fw.FSM_ZERO_TORQUE, fw.FSM_STAND_UP, False), fw.FSM_ZERO_TORQUE)

    def test_regular_mode_should_follow_only_stand_up(self):
        self.assertEqual(fw.next_state(fw.FSM_STAND_UP, fw.FSM_START, False), fw.FSM_START)
        self.assertEqual(fw.next_state(fw.FSM_DAMP, fw.FSM_START, False), fw.FSM_DAMP)

    def test_leaving_running_mode_should_take_damp(self):
        self.assertEqual(fw.next_state(fw.FSM_RUN, fw.FSM_STAND_UP, False), fw.FSM_RUN)
        self.assertEqual(fw.next_state(fw.FSM_RUN, fw.FSM_DAMP, False), fw.FSM_DAMP)

    def test_no_change_should_happen_while_arm_sdk_is_open(self):
        self.assertEqual(fw.next_state(fw.FSM_START, fw.FSM_DAMP, True), fw.FSM_START)

    def test_standing_up_from_lying_should_follow_only_damp(self):
        self.assertEqual(fw.next_state(fw.FSM_DAMP, fw.FSM_LIE_TO_STAND, False), fw.FSM_LIE_TO_STAND)
        self.assertEqual(fw.next_state(fw.FSM_ZERO_TORQUE, fw.FSM_LIE_TO_STAND, False), fw.FSM_ZERO_TORQUE)

    def test_squat_should_be_ignored_since_it_is_not_simulated(self):
        self.assertEqual(fw.next_state(fw.FSM_START, fw.FSM_SQUAT, False), fw.FSM_START)


class FirmwareTest(unittest.TestCase):
    def test_get_fsm_id_should_answer_as_the_driver_parses(self):
        code, out = fw.Firmware(fsm=fw.FSM_START).call(fw.API_GET_FSM_ID, "", 0.0, False)
        self.assertEqual((code, json.loads(out)), (0, {"data": 200}))

    def test_set_fsm_id_should_start_standing_from_damp(self):
        f = fw.Firmware(fsm=fw.FSM_DAMP)
        f.call(fw.API_SET_FSM_ID, json.dumps({"data": fw.FSM_STAND_UP}), 5.0, False)
        self.assertEqual(f.fsm, fw.FSM_STAND_UP)
        self.assertEqual(f.stand_started, 5.0)
        self.assertTrue(f.holds_up())

    def test_damp_should_stop_holding_the_robot_up(self):
        f = fw.Firmware(fsm=fw.FSM_START)
        f.call(fw.API_SET_FSM_ID, json.dumps({"data": fw.FSM_DAMP}), 0.0, False)
        self.assertFalse(f.holds_up())

    def test_set_velocity_should_read_lateral_forward_yaw(self):
        f = fw.Firmware(fsm=fw.FSM_START)
        f.call(fw.API_SET_VELOCITY, json.dumps({"velocity": [0.1, 0.4, 0.2], "duration": 1.0}), 10.0, False)
        v = f.current_velocity(10.5)
        self.assertEqual((v.forward, v.left, v.yaw), (0.4, 0.1, 0.2))

    def test_velocity_should_run_out_after_its_duration(self):
        f = fw.Firmware(fsm=fw.FSM_START)
        f.call(fw.API_SET_VELOCITY, json.dumps({"velocity": [0, 0.4, 0], "duration": 1.0}), 10.0, False)
        self.assertEqual(f.current_velocity(11.0).forward, 0.0)

    def test_velocity_should_be_ignored_when_not_walking(self):
        f = fw.Firmware(fsm=fw.FSM_STAND_UP)
        f.call(fw.API_SET_VELOCITY, json.dumps({"velocity": [0, 0.4, 0], "duration": 1.0}), 0.0, False)
        self.assertEqual(f.current_velocity(0.5).forward, 0.0)

    def test_running_mode_should_ignore_velocity_while_arm_sdk_is_open(self):
        f = fw.Firmware(fsm=fw.FSM_RUN)
        f.call(fw.API_SET_VELOCITY, json.dumps({"velocity": [0, 0.4, 0], "duration": 1.0}), 0.0, True)
        self.assertEqual(f.current_velocity(0.5).forward, 0.0)

    def test_gesture_should_be_refused_as_not_implemented(self):
        code, _ = fw.Firmware().call(fw.API_SET_ARM_TASK, json.dumps({"data": 26}), 0.0, False)
        self.assertEqual(code, fw.RPC_ERR_NOT_IMPLEMENTED)

    def test_malformed_parameter_should_be_refused(self):
        code, _ = fw.Firmware().call(fw.API_SET_FSM_ID, "{not json", 0.0, False)
        self.assertEqual(code, fw.RPC_ERR_BAD_PARAMETER)

    def test_motion_switcher_should_name_the_running_controller(self):
        self.assertEqual(json.loads(fw.motion_switcher_answer())["name"], "ai")


class GeometryTest(unittest.TestCase):
    def test_support_should_move_forward_along_its_heading(self):
        x, y, yaw = fw.move_support(0.0, 0.0, math.pi / 2, fw.Velocity(forward=1.0), 0.5)
        self.assertAlmostEqual(x, 0.0)
        self.assertAlmostEqual(y, 0.5)

    def test_tilt_should_be_zero_upright_and_ninety_degrees_on_its_side(self):
        self.assertAlmostEqual(fw.tilt(np.array([1.0, 0, 0, 0])), 0.0)
        half = math.sqrt(0.5)
        self.assertAlmostEqual(fw.tilt(np.array([half, half, 0, 0])), math.pi / 2)

    def test_rpy_should_read_a_pure_yaw(self):
        q = np.array([math.cos(0.3), 0, 0, math.sin(0.3)])
        roll, pitch, yaw = fw.rpy(q)
        self.assertAlmostEqual(yaw, 0.6)
        self.assertAlmostEqual(roll, 0.0)
        self.assertAlmostEqual(pitch, 0.0)


if __name__ == "__main__":
    unittest.main()
