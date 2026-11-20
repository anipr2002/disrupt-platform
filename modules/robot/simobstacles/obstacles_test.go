package simobstacles

import (
	"context"
	"errors"
	"testing"
	"time"

	"go.viam.com/rdk/services/worldstatestore"
)

func wall() Obstacle {
	return Obstacle{
		Name:        "wall",
		Parent:      "table",
		Translation: Vector{X: 10, Y: 300, Z: 400},
		Orientation: &Orientation{OZ: 1, Theta: 90},
		Geometry: Geometry{
			Type: "box", X: 300, Y: 40, Z: 300,
			Translation: &Vector{Z: 150},
		},
	}
}

func store(t *testing.T, conf *Config) *Store {
	t.Helper()
	s, err := New(worldstatestore.Named("obstacles"), conf)
	if err != nil {
		t.Fatalf("New: %v", err)
	}
	return s
}

func TestStoreShouldHoldEachObstacleWhereItWasPut(t *testing.T) {
	s := store(t, &Config{Obstacles: []Obstacle{wall()}})
	ctx := context.Background()

	uuids, err := s.ListUUIDs(ctx, nil)
	if err != nil || len(uuids) != 1 {
		t.Fatalf("ListUUIDs = %v, %v", uuids, err)
	}
	got, err := s.GetTransform(ctx, uuids[0], nil)
	if err != nil {
		t.Fatalf("GetTransform: %v", err)
	}

	in := got.GetPoseInObserverFrame()
	if got.GetReferenceFrame() != "wall" || in.GetReferenceFrame() != "table" {
		t.Errorf("named %q in %q", got.GetReferenceFrame(), in.GetReferenceFrame())
	}
	if p := in.GetPose(); p.X != 10 || p.Y != 300 || p.Z != 400 || p.OZ != 1 || p.Theta != 90 {
		t.Errorf("placed at %v", p)
	}
	box := got.GetPhysicalObject().GetBox().GetDimsMm()
	if box.GetX() != 300 || box.GetY() != 40 || box.GetZ() != 300 {
		t.Errorf("a box of %v", box)
	}
	if c := got.GetPhysicalObject().GetCenter(); c.GetZ() != 150 || c.GetOZ() != 1 {
		t.Errorf("centred at %v", c)
	}
	if got.GetPhysicalObject().GetLabel() != "wall" {
		t.Errorf("labelled %q", got.GetPhysicalObject().GetLabel())
	}
}

func TestStoreShouldPutAnObstacleWithNoParentInTheWorld(t *testing.T) {
	o := wall()
	o.Parent = ""
	s := store(t, &Config{Obstacles: []Obstacle{o}})

	got, err := s.GetTransform(context.Background(), []byte("obstacle-0"), nil)

	if err != nil || got.GetPoseInObserverFrame().GetReferenceFrame() != "world" {
		t.Errorf("GetTransform = %v, %v", got, err)
	}
}

func TestSilentStoreShouldAnswerNothingUntilTheCallerGivesUp(t *testing.T) {
	s := store(t, &Config{Obstacles: []Obstacle{wall()}, Silent: true})
	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()

	_, err := s.ListUUIDs(ctx, nil)

	if !errors.Is(err, context.DeadlineExceeded) {
		t.Errorf("ListUUIDs = %v, want the caller's deadline", err)
	}
}

func TestValidateShouldRefuseTwoObstaclesWithOneName(t *testing.T) {
	conf := &Config{Obstacles: []Obstacle{wall(), wall()}}

	if _, _, err := conf.Validate("services.0"); err == nil {
		t.Error("two walls were taken")
	}
}

func TestValidateShouldRefuseAShapeItCannotHold(t *testing.T) {
	for _, g := range []Geometry{
		{Type: "mesh"},
		{Type: "box", X: 1, Y: 0, Z: 1},
		{Type: "sphere"},
		{Type: "capsule", R: 10, L: 10},
	} {
		o := wall()
		o.Geometry = g
		if _, _, err := (&Config{Obstacles: []Obstacle{o}}).Validate("services.0"); err == nil {
			t.Errorf("%+v was taken", g)
		}
	}
}
