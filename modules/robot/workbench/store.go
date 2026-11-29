package workbench

import (
	"context"
	"errors"
	"fmt"
	"math"
	"sync"
	"time"

	"github.com/golang/geo/r3"
	commonpb "go.viam.com/api/common/v1"
	pb "go.viam.com/api/service/worldstatestore/v1"
	"google.golang.org/protobuf/proto"
	"google.golang.org/protobuf/types/known/structpb"

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/worldstatestore"
	"go.viam.com/rdk/spatialmath"
)

// WorldModel is disrupt:sim:workbench-world.
var WorldModel = resource.NewModel("disrupt", "sim", "workbench-world")

// How often the store looks at the bench's world for changes: the person walks at ten
// steps a second.
const lookEvery = 100 * time.Millisecond

// changeBuffer is how many changes wait for a slow client before newer ones are dropped
// for it: every ball turning red at once is 476.
const changeBuffer = 2048

func init() {
	resource.RegisterService(worldstatestore.API, WorldModel, resource.Registration[worldstatestore.Service, *BenchConfig]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (worldstatestore.Service, error) {
			c, err := resource.NativeConfig[*BenchConfig](conf)
			if err != nil {
				return nil, err
			}
			return NewStore(conf.ResourceName(), c.bench()), nil
		},
	})
}

// thing is one obstacle as the store last gave it.
type thing struct {
	shape  string // box, sphere or capsule
	c      r3.Vector
	ax     [3]r3.Vector
	size   r3.Vector // a box's size, or a sphere's radius in x, or a capsule's radius and length in x and y
	colour rgb
}

func alike(a, b r3.Vector) bool { return a.Sub(b).Norm() < 0.05 }

func (t thing) same(o thing) bool {
	return t.shape == o.shape && alike(t.c, o.c) && alike(t.ax[0], o.ax[0]) && alike(t.ax[1], o.ax[1]) &&
		alike(t.ax[2], o.ax[2]) && alike(t.size, o.size) && t.colour == o.colour
}

// things is everything the world holds that is not the robot, by name, in order.
func things(w *world) ([]string, map[string]thing) {
	names := []string{}
	out := map[string]thing{}
	add := func(name string, t thing) {
		names = append(names, name)
		out[name] = t
	}
	for _, b := range w.boxes() {
		add(b.name, thing{shape: "box", c: b.c, ax: b.ax, size: b.half.Mul(2), colour: b.colour})
	}
	add("person", thing{shape: "capsule", c: w.person.at.Add(r3.Vector{Z: personH / 2}),
		ax: upright, size: r3.Vector{X: personR, Y: personH}, colour: personGrey})
	for i, b := range w.balls {
		colour := ballRed
		if b.green {
			colour = ballGreen
		}
		add(fmt.Sprintf("ball-r%d-c%d", b.row, b.col),
			thing{shape: "sphere", c: w.ballAt(i), ax: upright, size: r3.Vector{X: ballR}, colour: colour})
	}
	return names, out
}

// orientationOf is a box's axes as viam's orientation.
func orientationOf(ax [3]r3.Vector) spatialmath.Orientation {
	m := []float64{
		ax[0].X, ax[1].X, ax[2].X,
		ax[0].Y, ax[1].Y, ax[2].Y,
		ax[0].Z, ax[1].Z, ax[2].Z,
	}
	rot, err := spatialmath.NewRotationMatrix(m)
	if err != nil {
		return spatialmath.NewZeroOrientation()
	}
	return rot
}

// transformOf is a thing as the world state store API gives it: placed in the world, its
// colour in its metadata as viam-server's own fake store puts it.
func transformOf(name string, t thing) *commonpb.Transform {
	ov := orientationOf(t.ax).OrientationVectorDegrees()
	geometry := &commonpb.Geometry{Center: &commonpb.Pose{OZ: 1}, Label: name}
	switch t.shape {
	case "sphere":
		geometry.GeometryType = &commonpb.Geometry_Sphere{Sphere: &commonpb.Sphere{RadiusMm: t.size.X}}
	case "capsule":
		geometry.GeometryType = &commonpb.Geometry_Capsule{Capsule: &commonpb.Capsule{RadiusMm: t.size.X, LengthMm: t.size.Y}}
	default:
		geometry.GeometryType = &commonpb.Geometry_Box{Box: &commonpb.RectangularPrism{
			DimsMm: &commonpb.Vector3{X: t.size.X, Y: t.size.Y, Z: t.size.Z}}}
	}
	round := func(v float64) float64 { return math.Round(v*100) / 100 }
	return &commonpb.Transform{
		ReferenceFrame: name,
		PoseInObserverFrame: &commonpb.PoseInFrame{
			ReferenceFrame: "world",
			Pose: &commonpb.Pose{
				X: round(t.c.X), Y: round(t.c.Y), Z: round(t.c.Z),
				OX: ov.OX, OY: ov.OY, OZ: ov.OZ, Theta: ov.Theta,
			},
		},
		PhysicalObject: geometry,
		Uuid:           []byte(name),
		Metadata: &structpb.Struct{Fields: map[string]*structpb.Value{
			"color": structpb.NewStructValue(&structpb.Struct{Fields: map[string]*structpb.Value{
				"r": structpb.NewNumberValue(t.colour.R),
				"g": structpb.NewNumberValue(t.colour.G),
				"b": structpb.NewNumberValue(t.colour.B),
			}}),
			"opacity": structpb.NewNumberValue(1),
		}},
	}
}

// Store is the world state store of the bench's world.
type Store struct {
	resource.Named
	resource.AlwaysRebuild
	bench string

	mu     sync.Mutex
	names  []string
	held   map[string]thing
	shown  map[string]*commonpb.Transform
	subs   map[chan worldstatestore.TransformChange]struct{}
	cancel context.CancelFunc
	done   chan struct{}
}

// NewStore follows the bench called `bench`.
func NewStore(name resource.Name, bench string) *Store {
	ctx, cancel := context.WithCancel(context.Background())
	s := &Store{
		Named:  name.AsNamed(),
		bench:  bench,
		held:   map[string]thing{},
		shown:  map[string]*commonpb.Transform{},
		subs:   map[chan worldstatestore.TransformChange]struct{}{},
		cancel: cancel,
		done:   make(chan struct{}),
	}
	s.refresh()
	go s.follow(ctx)
	return s
}

func (s *Store) follow(ctx context.Context) {
	defer close(s.done)
	ticker := time.NewTicker(lookEvery)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			s.refresh()
		}
	}
}

// refresh looks at the world, and tells every client following the store what changed.
func (s *Store) refresh() {
	var names []string
	now := map[string]thing{}
	if b, err := benchNamed(s.bench); err == nil {
		v := b.look()
		names, now = things(&v.w)
	}
	var changes []worldstatestore.TransformChange
	s.mu.Lock()
	for _, name := range names {
		t := now[name]
		old, had := s.held[name]
		if had && old.same(t) {
			continue
		}
		transform := transformOf(name, t)
		s.shown[name] = transform
		kind := pb.TransformChangeType_TRANSFORM_CHANGE_TYPE_ADDED
		if had {
			kind = pb.TransformChangeType_TRANSFORM_CHANGE_TYPE_UPDATED
		}
		// An update carries the whole transform and no field mask, so a client replaces
		// what it holds.
		changes = append(changes, worldstatestore.TransformChange{ChangeType: kind, Transform: transform})
	}
	for _, name := range s.names {
		if _, still := now[name]; !still {
			changes = append(changes, worldstatestore.TransformChange{
				ChangeType: pb.TransformChangeType_TRANSFORM_CHANGE_TYPE_REMOVED,
				Transform:  s.shown[name],
			})
			delete(s.shown, name)
		}
	}
	s.names, s.held = names, now
	for ch := range s.subs {
		for _, change := range changes {
			select {
			case ch <- change:
			default:
			}
		}
	}
	s.mu.Unlock()
}

// ListUUIDs names everything in the cell: each name is its id.
func (s *Store) ListUUIDs(ctx context.Context, extra map[string]any) ([][]byte, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := make([][]byte, 0, len(s.names))
	for _, name := range s.names {
		out = append(out, []byte(name))
	}
	return out, nil
}

// GetTransform gives one thing's place, shape and colour.
func (s *Store) GetTransform(ctx context.Context, uuid []byte, extra map[string]any) (*commonpb.Transform, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if t, ok := s.shown[string(uuid)]; ok {
		return proto.Clone(t).(*commonpb.Transform), nil
	}
	return nil, fmt.Errorf("nothing in the cell has the id %q", uuid)
}

// StreamTransformChanges sends every change to the caller until it hangs up.
func (s *Store) StreamTransformChanges(ctx context.Context, extra map[string]any) (*worldstatestore.TransformChangeStream, error) {
	ch := make(chan worldstatestore.TransformChange, changeBuffer)
	s.mu.Lock()
	s.subs[ch] = struct{}{}
	s.mu.Unlock()
	go func() {
		<-ctx.Done()
		s.mu.Lock()
		delete(s.subs, ch)
		s.mu.Unlock()
	}()
	return worldstatestore.NewTransformChangeStreamFromChannel(ctx, ch), nil
}

// DoCommand takes none.
func (s *Store) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	return nil, errors.New("disrupt:sim:workbench-world takes no commands; send them to the bench")
}

// Close stops following the bench.
func (s *Store) Close(ctx context.Context) error {
	s.cancel()
	<-s.done
	return nil
}
