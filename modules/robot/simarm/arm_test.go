package simarm

import (
	"context"
	"math"
	"strings"
	"sync"
	"testing"
	"time"

	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/components/arm/kinematics"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/resource"
)

func near(a, b, within float64) bool { return math.Abs(a-b) <= within }

func rad(deg float64) float64 { return deg * math.Pi / 180 }

func TestDurationShouldCruiseBetweenRampsOnALongStretch(t *testing.T) {
	p := Profile{Distance: 90, Speed: 10, Acceleration: 20}

	// 0.5 s up, 8.5 s at 10 °/s, 0.5 s down: 2.5 + 85 + 2.5 = 90°.
	if got := p.Duration(); !near(got, 9.5, 1e-9) {
		t.Fatalf("got %v s", got)
	}
}

func TestDurationShouldNeverReachTheSpeedOnAShortStretch(t *testing.T) {
	p := Profile{Distance: 2, Speed: 10, Acceleration: 20}

	// Speeding up for 1° and slowing for 1°: each sqrt(2·1/20) s.
	if got := p.Duration(); !near(got, 2*math.Sqrt(0.1), 1e-9) {
		t.Fatalf("got %v s", got)
	}
}

func TestDurationShouldBeDistanceOverSpeedWithNoAcceleration(t *testing.T) {
	p := Profile{Distance: 30, Speed: 10}

	if got := p.Duration(); !near(got, 3, 1e-9) {
		t.Fatalf("got %v s", got)
	}
}

func TestFractionShouldBeHalfWayAtHalfTheTime(t *testing.T) {
	for _, p := range []Profile{
		{Distance: 90, Speed: 10, Acceleration: 20},
		{Distance: 2, Speed: 10, Acceleration: 20},
	} {
		if got := p.Fraction(p.Duration() / 2); !near(got, 0.5, 1e-9) {
			t.Fatalf("%+v: got %v", p, got)
		}
	}
}

func TestFractionShouldGoAtTheSpeedWhileCruising(t *testing.T) {
	p := Profile{Distance: 90, Speed: 10, Acceleration: 20}

	gone := (p.Fraction(5) - p.Fraction(4)) * p.Distance

	if !near(gone, 10, 1e-9) {
		t.Fatalf("went %v° in a second", gone)
	}
}

func TestFractionShouldStartAtZeroAndEndAtOne(t *testing.T) {
	p := Profile{Distance: 90, Speed: 10, Acceleration: 20}

	if p.Fraction(0) != 0 || p.Fraction(p.Duration()) != 1 || p.Fraction(100) != 1 {
		t.Fatalf("got %v, %v, %v", p.Fraction(0), p.Fraction(p.Duration()), p.Fraction(100))
	}
}

func TestLimitedShouldKeepTheArmsOwnWhenNothingIsAsked(t *testing.T) {
	got := Limited(60, 120, nil)

	if got.Speed != 60 || got.Acceleration != 120 || got.AskedSpeed != nil || got.AskedAcceleration != nil {
		t.Fatalf("got %+v", got)
	}
}

func TestLimitedShouldGoNoFasterThanAsked(t *testing.T) {
	got := Limited(60, 120, &arm.MoveOptions{MaxVelRads: rad(10), MaxAccRads: rad(20)})

	if !near(got.Speed, 10, 1e-9) || !near(got.Acceleration, 20, 1e-9) {
		t.Fatalf("got %+v", got)
	}
	if got.AskedSpeed == nil || !near(*got.AskedSpeed, 10, 1e-9) {
		t.Fatalf("asked %v", got.AskedSpeed)
	}
}

func TestLimitedShouldNotGoFasterThanItsOwnWhenAskedFaster(t *testing.T) {
	got := Limited(60, 120, &arm.MoveOptions{MaxVelRads: rad(200)})

	if got.Speed != 60 {
		t.Fatalf("got %+v", got)
	}
}

func TestLimitedShouldTakeTheLowestPerJointCeiling(t *testing.T) {
	got := Limited(60, 120, &arm.MoveOptions{MaxVelRadsJoints: []float64{rad(30), rad(15), rad(40)}})

	if !near(got.Speed, 15, 1e-9) {
		t.Fatalf("got %+v", got)
	}
}

// clock is a clock a test moves on by hand.
type clock struct {
	mu sync.Mutex
	at time.Time
}

func (c *clock) now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.at
}

func (c *clock) add(d time.Duration) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.at = c.at.Add(d)
}

func ur5e(t *testing.T, c *clock) *Arm {
	t.Helper()
	model, err := kinematics.ModelFromName("ur5e", "arm1")
	if err != nil {
		t.Fatal(err)
	}
	named := resource.NewName(arm.API, "arm1").AsNamed()
	return newArm(named, model, 60, 120, logging.NewTestLogger(t), c.now)
}

// start begins a move through `waypoints` on its own goroutine, and gives back what it
// ends with.
func start(a *Arm, ctx context.Context, waypoints [][]referenceframe.Input, options *arm.MoveOptions) <-chan error {
	ended := make(chan error, 1)
	go func() { ended <- a.MoveThroughJointPositions(ctx, waypoints, options, nil) }()
	return ended
}

// moving waits until the arm says a move is under way.
func moving(t *testing.T, a *Arm) {
	t.Helper()
	for i := 0; i < 1000; i++ {
		if m, _ := a.IsMoving(context.Background()); m {
			return
		}
		time.Sleep(time.Millisecond)
	}
	t.Fatal("never moved")
}

func TestAMoveShouldTakeAsLongAsItsSpeedLimitSays(t *testing.T) {
	c := &clock{at: time.Unix(0, 0)}
	a := ur5e(t, c)
	to := []referenceframe.Input{rad(90), 0, 0, 0, 0, 0}

	ended := start(a, context.Background(), [][]referenceframe.Input{to},
		&arm.MoveOptions{MaxVelRads: rad(10), MaxAccRads: rad(20)})
	moving(t, a)
	c.add(9400 * time.Millisecond)
	before, _ := a.JointPositions(context.Background(), nil)
	stillMoving, _ := a.IsMoving(context.Background())
	c.add(100 * time.Millisecond)

	if err := <-ended; err != nil {
		t.Fatal(err)
	}
	if !stillMoving || before[0] >= to[0] {
		t.Fatalf("at 9.4 s: moving %v at %v rad", stillMoving, before[0])
	}
	after, _ := a.JointPositions(context.Background(), nil)
	if !near(after[0], to[0], 1e-12) {
		t.Fatalf("ended at %v rad", after[0])
	}
}

func TestStopShouldHoldTheArmWhereItIsAndEndTheMoveWithAnError(t *testing.T) {
	c := &clock{at: time.Unix(0, 0)}
	a := ur5e(t, c)
	to := []referenceframe.Input{rad(90), 0, 0, 0, 0, 0}
	ended := start(a, context.Background(), [][]referenceframe.Input{to},
		&arm.MoveOptions{MaxVelRads: rad(10), MaxAccRads: rad(20)})
	moving(t, a)
	c.add(5 * time.Second)

	if err := a.Stop(context.Background(), nil); err != nil {
		t.Fatal(err)
	}
	err := <-ended
	c.add(5 * time.Second)

	if err == nil || !strings.Contains(err.Error(), "stopped") {
		t.Fatalf("ended with %v", err)
	}
	held, _ := a.JointPositions(context.Background(), nil)
	// 2.5° speeding up, then 4.5 s at 10 °/s.
	if !near(held[0], rad(47.5), 1e-9) {
		t.Fatalf("held at %v°", held[0]*180/math.Pi)
	}
	if m, _ := a.IsMoving(context.Background()); m {
		t.Fatal("still moving")
	}
}

func TestAMoveWhoseCallerGoesAwayShouldStopTheArm(t *testing.T) {
	c := &clock{at: time.Unix(0, 0)}
	a := ur5e(t, c)
	ctx, cancel := context.WithCancel(context.Background())
	ended := start(a, ctx, [][]referenceframe.Input{{rad(90), 0, 0, 0, 0, 0}}, nil)
	moving(t, a)

	cancel()

	if err := <-ended; err == nil {
		t.Fatal("ended without an error")
	}
	if m, _ := a.IsMoving(context.Background()); m {
		t.Fatal("still moving")
	}
}

func TestDoCommandShouldSayWhatTheLastMoveWasAskedToGoAt(t *testing.T) {
	c := &clock{at: time.Unix(0, 0)}
	a := ur5e(t, c)
	ended := start(a, context.Background(), [][]referenceframe.Input{{rad(90), 0, 0, 0, 0, 0}},
		&arm.MoveOptions{MaxVelRads: rad(10), MaxAccRads: rad(20)})
	moving(t, a)
	c.add(time.Minute)
	if err := <-ended; err != nil {
		t.Fatal(err)
	}

	got, err := a.DoCommand(context.Background(), map[string]interface{}{"last_move": true})
	if err != nil {
		t.Fatal(err)
	}

	last := got["last_move"].(map[string]interface{})
	if !near(last["asked_speed_degs_per_sec"].(float64), 10, 1e-9) ||
		!near(last["acceleration_degs_per_sec2"].(float64), 20, 1e-9) ||
		!near(last["seconds"].(float64), 9.5, 1e-9) {
		t.Fatalf("got %v", last)
	}
}

func TestValidateShouldAskForAnArmModel(t *testing.T) {
	_, _, err := (&Config{}).Validate("arm1")

	if err == nil || !strings.Contains(err.Error(), "arm-model") {
		t.Fatalf("got %v", err)
	}
}
