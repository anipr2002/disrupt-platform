package simrover

import (
	"context"
	"math"
	"sync"
	"testing"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/base"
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

func newBase(t *testing.T) (*Base, *clock) {
	t.Helper()
	c := &clock{t: time.Unix(1000, 0)}
	return NewBase(base.Named("rover"), BaseConfig{}, c.now), c
}

func TestSetVelocityShouldMoveTheBaseForwardsAlongY(t *testing.T) {
	b, c := newBase(t)
	ctx := context.Background()

	_ = b.SetVelocity(ctx, r3.Vector{Y: 250}, r3.Vector{}, nil)
	c.advance(2 * time.Second)

	if p := b.Pose(); !near(p.Y, 500, 1e-9) || !near(p.X, 0, 1e-9) {
		t.Fatalf("got %+v", p)
	}
}

func TestSetPowerShouldDriveAtAShareOfFullSpeed(t *testing.T) {
	b, c := newBase(t)
	ctx := context.Background()

	_ = b.SetPower(ctx, r3.Vector{Y: 0.5}, r3.Vector{Z: -1}, nil)
	c.advance(time.Second)

	twist := b.motion.Twist()
	if twist.Linear != 250 || twist.Angular != -90 {
		t.Fatalf("got %+v", twist)
	}
}

func TestSetPowerShouldHoldPowerWithinFull(t *testing.T) {
	b, _ := newBase(t)

	_ = b.SetPower(context.Background(), r3.Vector{Y: 3}, r3.Vector{}, nil)

	if got := b.motion.Twist().Linear; got != 500 {
		t.Fatalf("got %v", got)
	}
}

func TestStopShouldKeepTheBaseWhereItGot(t *testing.T) {
	b, c := newBase(t)
	ctx := context.Background()
	_ = b.SetVelocity(ctx, r3.Vector{Y: 100}, r3.Vector{}, nil)
	c.advance(time.Second)

	_ = b.Stop(ctx, nil)
	c.advance(time.Minute)

	moving, _ := b.IsMoving(ctx)
	if p := b.Pose(); !near(p.Y, 100, 1e-9) || moving {
		t.Fatalf("got %+v, moving %v", p, moving)
	}
}

func TestMoveStraightShouldEndTheDistanceAwayAndStill(t *testing.T) {
	// A real clock: the move waits for its own end.
	b := NewBase(base.Named("rover"), BaseConfig{}, time.Now)

	if err := b.MoveStraight(context.Background(), -60, 600, nil); err != nil {
		t.Fatal(err)
	}

	moving, _ := b.IsMoving(context.Background())
	if p := b.Pose(); !near(p.Y, -60, 1e-9) || moving {
		t.Fatalf("got %+v, moving %v", p, moving)
	}
}

func TestSpinShouldTurnByTheAngleAndStop(t *testing.T) {
	b := NewBase(base.Named("rover"), BaseConfig{}, time.Now)

	if err := b.Spin(context.Background(), 30, 600, nil); err != nil {
		t.Fatal(err)
	}

	if p := b.Pose(); !near(p.Theta*180/math.Pi, 30, 1e-9) {
		t.Fatalf("got %v°", p.Theta*180/math.Pi)
	}
}

func TestStopShouldEndAMoveUnderWay(t *testing.T) {
	b := NewBase(base.Named("rover"), BaseConfig{}, time.Now)
	done := make(chan error, 1)
	go func() { done <- b.MoveStraight(context.Background(), 10_000, 100, nil) }()
	time.Sleep(20 * time.Millisecond)

	_ = b.Stop(context.Background(), nil)

	select {
	case <-done:
	case <-time.After(time.Second):
		t.Fatal("the move did not end")
	}
	if moving, _ := b.IsMoving(context.Background()); moving {
		t.Fatal("still moving")
	}
}

func TestDoCommandShouldGiveThePoseInMillimetresAndDegrees(t *testing.T) {
	b, c := newBase(t)
	_ = b.SetVelocity(context.Background(), r3.Vector{}, r3.Vector{Z: 45}, nil)
	c.advance(time.Second)

	got, err := b.DoCommand(context.Background(), map[string]interface{}{"pose": true})

	if err != nil || !near(got["theta_deg"].(float64), 45, 1e-9) || got["angular_degs_per_sec"] != 45.0 {
		t.Fatalf("got %v, %v", got, err)
	}
}

func TestPropertiesShouldGiveTheSizesInMetres(t *testing.T) {
	b := NewBase(base.Named("rover"), BaseConfig{WidthMM: 350, WheelCircumferenceMM: 220}, time.Now)

	got, _ := b.Properties(context.Background(), nil)

	if got.WidthMeters != 0.35 || got.WheelCircumferenceMeters != 0.22 {
		t.Fatalf("got %+v", got)
	}
}
