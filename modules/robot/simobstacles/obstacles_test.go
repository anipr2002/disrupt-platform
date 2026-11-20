package simobstacles

import (
	"context"
	"errors"
	"testing"
	"time"

	pb "go.viam.com/api/service/worldstatestore/v1"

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

func TestValidateShouldRefuseAPathSteppedTooFast(t *testing.T) {
	o := wall()
	o.Path = []Vector{{X: 1}, {X: 2}}
	o.EveryMs = MinEveryMs - 1

	if _, _, err := (&Config{Obstacles: []Obstacle{o}}).Validate("services.0"); err == nil {
		t.Error("a path stepped every 9 ms was taken")
	}
}

func TestValidateShouldRefuseALookOutOfRange(t *testing.T) {
	tooOpaque := 1.5
	for _, o := range []Obstacle{
		{Color: &Color{R: 256}},
		{Color: &Color{G: -1}},
		{Opacity: &tooOpaque},
	} {
		w := wall()
		w.Color, w.Opacity = o.Color, o.Opacity
		if _, _, err := (&Config{Obstacles: []Obstacle{w}}).Validate("services.0"); err == nil {
			t.Errorf("colour %+v, opacity %v was taken", o.Color, o.Opacity)
		}
	}
}

func TestStoreShouldGiveAnObstaclesColourAndOpacityAsViamServersFakeDoes(t *testing.T) {
	o := wall()
	half := 0.5
	o.Color, o.Opacity = &Color{R: 79, G: 70, B: 229}, &half
	s := store(t, &Config{Obstacles: []Obstacle{o}})

	got, err := s.GetTransform(context.Background(), []byte("obstacle-0"), nil)
	if err != nil {
		t.Fatalf("GetTransform: %v", err)
	}

	fields := got.GetMetadata().GetFields()
	colour := fields["color"].GetStructValue().GetFields()
	if colour["r"].GetNumberValue() != 79 || colour["g"].GetNumberValue() != 70 || colour["b"].GetNumberValue() != 229 {
		t.Errorf("coloured %v", colour)
	}
	if fields["opacity"].GetNumberValue() != 0.5 {
		t.Errorf("opacity %v", fields["opacity"])
	}
}

func TestStoreShouldGiveNoMetadataForAnObstacleWithNoLook(t *testing.T) {
	s := store(t, &Config{Obstacles: []Obstacle{wall()}})

	got, _ := s.GetTransform(context.Background(), []byte("obstacle-0"), nil)

	if got.GetMetadata() != nil {
		t.Errorf("metadata %v", got.GetMetadata())
	}
}

func walker() Obstacle {
	o := wall()
	o.Path = []Vector{{X: 1}, {X: 2}, {X: 3}}
	o.EveryMs = 20
	return o
}

func TestStoreShouldStartAnObstacleOnAPathWhereTheClockSaysItIs(t *testing.T) {
	before := time.Now()
	s := store(t, &Config{Obstacles: []Obstacle{walker()}})
	defer s.Close(context.Background())
	after := time.Now()

	got, _ := s.GetTransform(context.Background(), []byte("obstacle-0"), nil)

	x := got.GetPoseInObserverFrame().GetPose().GetX()
	allowed := map[float64]bool{}
	for _, at := range []time.Time{before, after} {
		allowed[float64(stepAt(at, 20, 3)+1)] = true
	}
	if !allowed[x] {
		t.Errorf("at x = %v, want one of %v", x, allowed)
	}
}

func TestStoreShouldSendEachStepAlongAPathToEveryoneFollowingIt(t *testing.T) {
	s := store(t, &Config{Obstacles: []Obstacle{walker()}})
	defer s.Close(context.Background())
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	first, err := s.StreamTransformChanges(ctx, nil)
	if err != nil {
		t.Fatalf("StreamTransformChanges: %v", err)
	}
	second, _ := s.StreamTransformChanges(ctx, nil)

	for _, stream := range []*worldstatestore.TransformChangeStream{first, second} {
		change, err := stream.Next()
		if err != nil {
			t.Fatalf("Next: %v", err)
		}
		if change.ChangeType != pb.TransformChangeType_TRANSFORM_CHANGE_TYPE_UPDATED {
			t.Errorf("a change of type %v", change.ChangeType)
		}
		if len(change.UpdatedFields) != 1 || change.UpdatedFields[0] != "pose_in_observer_frame" {
			t.Errorf("fields %v", change.UpdatedFields)
		}
		if change.Transform.GetReferenceFrame() != "wall" || change.Transform.GetPhysicalObject() == nil {
			t.Errorf("not the whole transform: %v", change.Transform)
		}
	}
}

func TestNextStepShouldBeTheNextWholeMultipleOfTheStepByTheClock(t *testing.T) {
	every := 20 * time.Millisecond

	for _, c := range []struct{ at, want int64 }{
		{1_000_000_000, 1_020_000_000},
		{1_000_000_001, 1_020_000_000},
		{1_019_999_999, 1_020_000_000},
	} {
		if got := nextStep(time.Unix(0, c.at), every).UnixNano(); got != c.want {
			t.Errorf("nextStep(%d) = %d, want %d", c.at, got, c.want)
		}
	}
}

func TestStepAtShouldGoRoundThePathOncePerStepsOfTheClock(t *testing.T) {
	got := []int{}
	for ms := int64(0); ms < 140; ms += 20 {
		got = append(got, stepAt(time.UnixMilli(1_000_000_000_000+ms), 20, 3))
	}

	// 1e12 ms is 5e10 steps of 20 ms, which is 2 more than a multiple of 3.
	want := []int{2, 0, 1, 2, 0, 1, 2}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("steps %v, want %v", got, want)
		}
	}
}

func TestStoreToldNotToStreamShouldRefuseTheStream(t *testing.T) {
	off := false
	s := store(t, &Config{Obstacles: []Obstacle{wall()}, Stream: &off})

	_, err := s.StreamTransformChanges(context.Background(), nil)

	if !errors.Is(err, ErrNoStream) {
		t.Errorf("StreamTransformChanges = %v, want ErrNoStream", err)
	}
}

func TestCloseShouldStopEveryStep(t *testing.T) {
	s := store(t, &Config{Obstacles: []Obstacle{walker()}})
	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	stream, _ := s.StreamTransformChanges(ctx, nil)

	if err := s.Close(context.Background()); err != nil {
		t.Fatalf("Close: %v", err)
	}

	if change, err := stream.Next(); err == nil {
		t.Errorf("a step after closing: %v", change)
	}
}
