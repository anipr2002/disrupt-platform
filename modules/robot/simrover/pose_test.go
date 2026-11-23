package simrover

import (
	"math"
	"testing"
	"time"
)

func near(a, b, tolerance float64) bool {
	return math.Abs(a-b) <= tolerance
}

func TestAfterShouldDriveStraightAlongYWhenFacingAhead(t *testing.T) {
	got := Pose{}.After(Twist{Linear: 200}, 2*time.Second)

	if !near(got.X, 0, 1e-9) || !near(got.Y, 400, 1e-9) || got.Theta != 0 {
		t.Fatalf("got %+v", got)
	}
}

func TestAfterShouldDriveTowardsMinusXWhenTurnedLeftAQuarter(t *testing.T) {
	got := Pose{Theta: math.Pi / 2}.After(Twist{Linear: 100}, time.Second)

	if !near(got.X, -100, 1e-9) || !near(got.Y, 0, 1e-9) {
		t.Fatalf("got %+v", got)
	}
}

func TestAfterShouldTurnAnticlockwiseForAPositiveTurnRate(t *testing.T) {
	got := Pose{}.After(Twist{Angular: 90}, time.Second)

	if !near(got.Theta, math.Pi/2, 1e-12) || got.X != 0 || got.Y != 0 {
		t.Fatalf("got %+v", got)
	}
}

func TestAfterShouldFollowAnArcWhenDrivingAndTurning(t *testing.T) {
	// A half circle at 90°/s and π·r/2 mm/s for two seconds ends 2r to the left.
	r := 500.0
	got := Pose{}.After(Twist{Linear: math.Pi * r / 2, Angular: 90}, 2*time.Second)

	if !near(got.X, -2*r, 1e-6) || !near(got.Y, 0, 1e-6) || !near(got.Theta, math.Pi, 1e-12) {
		t.Fatalf("got %+v", got)
	}
}

func TestAfterShouldKeepTheHeadingWithinOneTurn(t *testing.T) {
	got := Pose{}.After(Twist{Angular: -90}, time.Second)

	if !near(got.Theta, 3*math.Pi/2, 1e-12) {
		t.Fatalf("got %v", got.Theta)
	}
}

func TestMotionShouldNotDependOnHowOftenItIsAsked(t *testing.T) {
	start := time.Unix(0, 0)
	m := NewMotion(Pose{}, start).Drive(Twist{Linear: 300, Angular: 20}, start)
	for i := 1; i < 100; i++ {
		_ = m.At(start.Add(time.Duration(i) * 10 * time.Millisecond))
	}
	once := NewMotion(Pose{}, start).Drive(Twist{Linear: 300, Angular: 20}, start)

	a, b := m.At(start.Add(time.Second)), once.At(start.Add(time.Second))
	if a != b {
		t.Fatalf("%+v != %+v", a, b)
	}
}

func TestMotionShouldKeepWhereItGotWhenItStops(t *testing.T) {
	start := time.Unix(0, 0)
	m := NewMotion(Pose{}, start).Drive(Twist{Linear: 100}, start)
	m = m.Drive(Twist{}, start.Add(time.Second))

	got := m.At(start.Add(time.Hour))
	if !near(got.Y, 100, 1e-9) || m.Twist().Moving() {
		t.Fatalf("got %+v", got)
	}
}
