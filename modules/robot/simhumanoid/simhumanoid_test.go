package simhumanoid

import (
	"context"
	"errors"
	"math"
	"slices"
	"sync"
	"testing"
	"time"

	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/resource"
)

// clock is a time that moves only when told to.
type clock struct {
	mu sync.Mutex
	t  time.Time
}

func (c *clock) now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.t
}

func (c *clock) advance(d time.Duration) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.t = c.t.Add(d)
}

func newTestArm(t *testing.T) (*Arm, *clock) {
	t.Helper()
	model, err := ArmKinematics("left", "left-arm")
	if err != nil {
		t.Fatal(err)
	}
	c := &clock{t: time.Unix(1000, 0)}
	return newArm(arm.Named("left-arm").AsNamed(), model, ArmConfig{Side: "left"}, c.now), c
}

func degrees(values ...float64) []referenceframe.Input {
	out := make([]referenceframe.Input, 7)
	for i, v := range values {
		out[i] = v * math.Pi / 180
	}
	return out
}

func joint(t *testing.T, a *Arm, j int) float64 {
	t.Helper()
	joints, err := a.JointPositions(context.Background(), nil)
	if err != nil {
		t.Fatal(err)
	}
	return joints[j] * 180 / math.Pi
}

func TestBodyShouldBeATreeOf15JointsEndingAtTheTorso(t *testing.T) {
	model, err := BodyKinematics("body")
	if err != nil {
		t.Fatal(err)
	}
	if n := len(model.DoF()); n != 15 {
		t.Fatalf("got %d joints", n)
	}
	// Breadth first from the pelvis, each frame's children by name, as viam-server orders
	// a tree's inputs and the G1 driver's body lists them.
	want := []string{
		"left_hip_pitch_joint", "right_hip_pitch_joint", "waist_yaw_joint",
		"left_hip_roll_joint", "right_hip_roll_joint", "waist_roll_joint",
		"left_hip_yaw_joint", "right_hip_yaw_joint", "waist_pitch_joint",
		"left_knee_joint", "right_knee_joint",
		"left_ankle_pitch_joint", "right_ankle_pitch_joint",
		"left_ankle_roll_joint", "right_ankle_roll_joint",
	}
	simple, ok := model.(*referenceframe.SimpleModel)
	if !ok {
		t.Fatalf("a %T", model)
	}
	if got := simple.MoveableFrameNames(); !slices.Equal(got, want) {
		t.Fatalf("got %v", got)
	}
	// The end is torso_link: the waist roll joint's origin is 44 mm above the pelvis,
	// and the torso has no offset of its own.
	end, err := model.Transform(make([]referenceframe.Input, 15))
	if err != nil {
		t.Fatal(err)
	}
	if p := end.Point(); math.Abs(p.Z-44) > 1e-6 || math.Abs(p.X+3.9635) > 1e-6 || math.Abs(p.Y) > 1e-6 {
		t.Fatalf("the end is at %v", p)
	}
}

func TestArmsShouldHaveSevenJointsEachAndHangBesideTheTorso(t *testing.T) {
	for side, sign := range map[string]float64{"left": 1, "right": -1} {
		model, err := ArmKinematics(side, side)
		if err != nil {
			t.Fatal(err)
		}
		if n := len(model.DoF()); n != 7 {
			t.Fatalf("%s: got %d joints", side, n)
		}
		palm, err := model.Transform(make([]referenceframe.Input, 7))
		if err != nil {
			t.Fatal(err)
		}
		if p := palm.Point(); p.Y*sign < 100 || p.Z > 100 {
			t.Fatalf("%s palm at %v: not down beside the torso", side, p)
		}
	}
}

func TestMoveToJointPositionsShouldAnswerAtOnceAndSnapFasterThanAnyLimit(t *testing.T) {
	a, c := newTestArm(t)
	ctx := context.Background()
	start := c.now()

	if err := a.MoveToJointPositions(ctx, degrees(0, 0, 0, 60), nil); err != nil {
		t.Fatal(err)
	}
	if got := joint(t, a, 3); got != 0 {
		t.Fatalf("moved before any time passed: %v", got)
	}
	c.advance(100 * time.Millisecond)
	if got := joint(t, a, 3); math.Abs(got-36) > 0.5 {
		t.Fatalf("after 100 ms at 360 °/s the elbow should be at 36°, is at %v", got)
	}
	c.advance(time.Second)
	if got := joint(t, a, 3); math.Abs(got-60) > 1e-6 {
		t.Fatalf("got %v", got)
	}
	speed, j := a.Fastest(start, 100*time.Millisecond)
	if j != 3 || math.Abs(speed-360) > 1 {
		t.Fatalf("fastest %v °/s on joint %d", speed, j)
	}
}

func TestSmallStepsShouldBeFollowedNoFasterThanTheyAreSent(t *testing.T) {
	a, c := newTestArm(t)
	ctx := context.Background()
	start := c.now()

	// 0.2° every 20 ms: 10 °/s.
	for i := 1; i <= 100; i++ {
		if err := a.MoveToJointPositions(ctx, degrees(0, 0, 0, 0.2*float64(i)), nil); err != nil {
			t.Fatal(err)
		}
		c.advance(20 * time.Millisecond)
	}
	speed, _ := a.Fastest(start, 100*time.Millisecond)
	if speed > 10.01 || speed < 9 {
		t.Fatalf("fastest over 100 ms: %v °/s", speed)
	}
}

func TestMoveThroughJointPositionsShouldIgnoreItsSpeedLimit(t *testing.T) {
	a, c := newTestArm(t)
	ctx := context.Background()
	start := c.now()
	slow := &arm.MoveOptions{MaxVelRads: 1 * math.Pi / 180}

	if err := a.MoveThroughJointPositions(ctx, [][]referenceframe.Input{degrees(0, 0, 0, 30)}, slow, nil); err != nil {
		t.Fatal(err)
	}
	c.advance(time.Second)
	if speed, _ := a.Fastest(start, 50*time.Millisecond); speed < 300 {
		t.Fatalf("asked for 1 °/s, went %v °/s: it should not have listened", speed)
	}
}

func TestMoveThroughJointPositionsShouldHoldEachWaypointABriefWhile(t *testing.T) {
	a, _ := newTestArm(t)
	ctx := context.Background()

	began := time.Now()
	waypoints := [][]referenceframe.Input{degrees(0, 0, 0, 10), degrees(0, 0, 0, 20), degrees(0, 0, 0, 30)}
	if err := a.MoveThroughJointPositions(ctx, waypoints, nil, nil); err != nil {
		t.Fatal(err)
	}
	if took := time.Since(began); took < 300*time.Millisecond {
		t.Fatalf("took %v for three waypoints", took)
	}
}

func TestStopShouldLeaveTheArmGoingToItsSetpoint(t *testing.T) {
	a, c := newTestArm(t)
	ctx := context.Background()

	_ = a.MoveToJointPositions(ctx, degrees(0, 0, 0, 60), nil)
	c.advance(20 * time.Millisecond)
	if moving, _ := a.IsMoving(ctx); !moving {
		t.Fatal("not moving after a command")
	}
	if err := a.Stop(ctx, nil); err != nil {
		t.Fatal(err)
	}
	if moving, _ := a.IsMoving(ctx); moving {
		t.Fatal("still says moving after Stop")
	}
	c.advance(time.Second)
	if got := joint(t, a, 3); math.Abs(got-60) > 1e-6 {
		t.Fatalf("stopped at %v°: Stop should change nothing but the flag", got)
	}
}

func TestIsMovingShouldFallAfterHalfASecond(t *testing.T) {
	a, c := newTestArm(t)
	ctx := context.Background()

	_ = a.MoveToJointPositions(ctx, degrees(0, 0, 0, 1), nil)
	c.advance(499 * time.Millisecond)
	if moving, _ := a.IsMoving(ctx); !moving {
		t.Fatal("should still say moving")
	}
	c.advance(2 * time.Millisecond)
	if moving, _ := a.IsMoving(ctx); moving {
		t.Fatal("should no longer say moving")
	}
}

func TestMoveShouldRefuseJointsOutOfLimits(t *testing.T) {
	a, _ := newTestArm(t)
	if err := a.MoveToJointPositions(context.Background(), degrees(0, 0, 0, 170), nil); err == nil {
		t.Fatal("an elbow at 170° should be refused")
	}
}

func TestFastestShouldSayNothingBeforeAWindowHasPassed(t *testing.T) {
	a, c := newTestArm(t)
	c.advance(10 * time.Millisecond)
	if _, j := a.Fastest(c.now(), 100*time.Millisecond); j != -1 {
		t.Fatalf("joint %d", j)
	}
}

func TestBodyShouldRefuseEveryMove(t *testing.T) {
	model, err := BodyKinematics("body")
	if err != nil {
		t.Fatal(err)
	}
	b := &Body{Named: arm.Named("body").AsNamed(), model: model, joints: make([]float64, 15)}
	ctx := context.Background()
	zero := make([]referenceframe.Input, 15)
	for name, err := range map[string]error{
		"MoveToJointPositions":      b.MoveToJointPositions(ctx, zero, nil),
		"MoveThroughJointPositions": b.MoveThroughJointPositions(ctx, [][]referenceframe.Input{zero}, nil, nil),
		"MoveToPosition":            b.MoveToPosition(ctx, nil, nil),
		"GoToInputs":                b.GoToInputs(ctx, zero),
	} {
		if !errors.Is(err, ErrReadOnly) {
			t.Errorf("%s: got %v", name, err)
		}
	}
}

func TestModeShouldStartStandingAndNameItsPositions(t *testing.T) {
	m := NewMode(resource.NewName(resource.APINamespaceRDK.WithComponentType("switch"), "mode").AsNamed())
	ctx := context.Background()
	if p, _ := m.GetPosition(ctx, nil); Modes[p] != "stand" {
		t.Fatalf("starts at %s", Modes[p])
	}
	n, labels, _ := m.GetNumberOfPositions(ctx, nil)
	if n != 5 || !slices.Equal(labels, []string{"zero_torque", "damp", "sit", "stand", "walk"}) {
		t.Fatalf("got %d %v", n, labels)
	}
	if err := m.SetPosition(ctx, 1, nil); err != nil {
		t.Fatal(err)
	}
	if p, _ := m.GetPosition(ctx, nil); p != 1 {
		t.Fatalf("got %d", p)
	}
	if said, _ := m.DoCommand(ctx, map[string]interface{}{"mode": true}); said["mode"] != "damp" {
		t.Fatalf("got %v", said)
	}
	if err := m.SetPosition(ctx, 5, nil); err == nil {
		t.Fatal("position 5 should be refused")
	}
}

func TestGenericShouldRememberTheModeCommandsItTook(t *testing.T) {
	g := NewGeneric(resource.NewName(resource.APINamespaceRDK.WithComponentType("generic"), "g1").AsNamed())
	ctx := context.Background()
	_, _ = g.DoCommand(ctx, map[string]interface{}{"command": "get_modes"})
	_, _ = g.DoCommand(ctx, map[string]interface{}{"command": "set_fsm_id", "id": 1.0})
	got, _ := g.DoCommand(ctx, map[string]interface{}{"taken": true})
	taken, _ := got["taken"].([]interface{})
	if len(taken) != 1 || taken[0].(map[string]interface{})["id"] != 1.0 {
		t.Fatalf("got %v", got)
	}
}
