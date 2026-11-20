// Package simobstacles is a world state store that holds the obstacles its
// configuration gives it: model disrupt:sim:obstacles.
//
// A world state store is how a module tells viam-server's clients about things in the
// world that are not parts of the machine: shapes a camera saw, a shelf mapped once.
// viam-server's own fake store moves and resizes its shapes as it runs, so nothing can
// be placed where a test needs it. This one holds still, in the frame it is told,
// unless told to step along a path; can be told to fall silent, as a store whose
// source has hung does; and can be told not to stream its changes, as a store built
// before streaming was asked of stores, so a client's handling of each can be tried
// with no hardware.
//
// Configuration:
//
//	{
//	  "obstacles": [
//	    { "name": "wall", "parent": "world",
//	      "translation": { "x": 0, "y": 300, "z": 400 },
//	      "orientation": { "o_x": 0, "o_y": 0, "o_z": 1, "theta": 90 },
//	      "geometry": { "type": "box", "x": 300, "y": 40, "z": 300,
//	                    "translation": { "x": 0, "y": 0, "z": 0 } },
//	      "color": { "r": 79, "g": 70, "b": 229 }, "opacity": 0.5,
//	      "path": [ { "x": 0, "y": 300, "z": 400 }, { "x": 0, "y": -300, "z": 400 } ],
//	      "every_ms": 1000 }
//	  ],
//	  "silent": false,
//	  "stream": true
//	}
//
// Sizes and places are in millimetres, the orientation is viam's orientation vector in
// degrees, and the geometry's own translation places its centre in the obstacle's
// frame, as a part's geometry does in viam-server's configuration. Geometry types are
// box (x, y, z), sphere (r) and capsule (r, l).
//
// "color" (bytes) and "opacity" (0 to 1) go in the transform's metadata as
// viam-server's own fake store puts them. With "path", the obstacle is at one of the
// path's places at a time, in turn, and steps to the next every "every_ms"
// milliseconds, at whole multiples of it by the Unix clock, so whoever watches knows
// when each step was made; "translation" is then unused. Each step is sent to every
// client following the store's changes, the whole transform with the field mask
// "pose_in_observer_frame".
//
// With "silent", every call waits until its caller gives up; a stream of changes is
// opened and sends nothing. With "stream" false, asking for the stream of changes
// fails at once, and only ListUUIDs and GetTransform answer.
package simobstacles

import (
	"context"
	"errors"
	"fmt"
	"sync"
	"time"

	commonpb "go.viam.com/api/common/v1"
	pb "go.viam.com/api/service/worldstatestore/v1"
	"google.golang.org/protobuf/proto"
	"google.golang.org/protobuf/types/known/structpb"

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/worldstatestore"
)

// Model is disrupt:sim:obstacles.
var Model = resource.NewModel("disrupt", "sim", "obstacles")

// MinEveryMs is the shortest step along a path: a step is a change sent to every
// client, and a path is for tests and measurements, not a firehose.
const MinEveryMs = 10

// subscriberBuffer is how many changes wait for a slow client before newer ones are
// dropped for it, so one slow client cannot hold up the others or the store.
const subscriberBuffer = 256

func init() {
	resource.RegisterService(worldstatestore.API, Model, resource.Registration[worldstatestore.Service, *Config]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (worldstatestore.Service, error) {
			native, err := resource.NativeConfig[*Config](conf)
			if err != nil {
				return nil, err
			}
			return New(conf.ResourceName(), native)
		},
	})
}

// Vector is a translation in millimetres.
type Vector struct {
	X float64 `json:"x"`
	Y float64 `json:"y"`
	Z float64 `json:"z"`
}

// Orientation is viam's orientation vector, theta in degrees.
type Orientation struct {
	OX    float64 `json:"o_x"`
	OY    float64 `json:"o_y"`
	OZ    float64 `json:"o_z"`
	Theta float64 `json:"theta"`
}

// Geometry is an obstacle's shape, in the form of a part's geometry in viam-server's
// configuration.
type Geometry struct {
	Type        string  `json:"type"`
	X           float64 `json:"x,omitempty"`
	Y           float64 `json:"y,omitempty"`
	Z           float64 `json:"z,omitempty"`
	R           float64 `json:"r,omitempty"`
	L           float64 `json:"l,omitempty"`
	Translation *Vector `json:"translation,omitempty"`
}

// Color is a colour in bytes.
type Color struct {
	R float64 `json:"r"`
	G float64 `json:"g"`
	B float64 `json:"b"`
}

// Obstacle is one thing the store holds.
type Obstacle struct {
	Name        string       `json:"name"`
	Parent      string       `json:"parent,omitempty"`
	Translation Vector       `json:"translation"`
	Orientation *Orientation `json:"orientation,omitempty"`
	Geometry    Geometry     `json:"geometry"`
	Color       *Color       `json:"color,omitempty"`
	Opacity     *float64     `json:"opacity,omitempty"`
	Path        []Vector     `json:"path,omitempty"`
	EveryMs     int64        `json:"every_ms,omitempty"`
}

// Config is the store's configuration.
type Config struct {
	Obstacles []Obstacle `json:"obstacles"`
	Silent    bool       `json:"silent,omitempty"`
	// Stream is true unless set false.
	Stream *bool `json:"stream,omitempty"`
}

// Validate refuses an obstacle with no name, two with one name, a shape that is not a
// box, sphere or capsule of some size, a colour or opacity out of range, and a path
// stepped along too fast.
func (c *Config) Validate(path string) ([]string, []string, error) {
	seen := map[string]bool{}
	for i, o := range c.Obstacles {
		if o.Name == "" {
			return nil, nil, fmt.Errorf("%s: obstacle %d has no name", path, i)
		}
		if seen[o.Name] {
			return nil, nil, fmt.Errorf("%s: two obstacles are called %s", path, o.Name)
		}
		seen[o.Name] = true
		if _, err := shape(o.Geometry); err != nil {
			return nil, nil, fmt.Errorf("%s: obstacle %s: %w", path, o.Name, err)
		}
		if err := o.validateLook(); err != nil {
			return nil, nil, fmt.Errorf("%s: obstacle %s: %w", path, o.Name, err)
		}
		if len(o.Path) > 0 && o.EveryMs < MinEveryMs {
			return nil, nil, fmt.Errorf("%s: obstacle %s: every_ms must be at least %d", path, o.Name, MinEveryMs)
		}
	}
	return nil, nil, nil
}

func (o Obstacle) validateLook() error {
	if c := o.Color; c != nil {
		for _, v := range []float64{c.R, c.G, c.B} {
			if v < 0 || v > 255 {
				return errors.New("a colour's r, g and b are 0 to 255")
			}
		}
	}
	if o.Opacity != nil && (*o.Opacity < 0 || *o.Opacity > 1) {
		return errors.New("opacity is 0 to 1")
	}
	return nil
}

// Store is the world state store.
type Store struct {
	resource.Named
	resource.AlwaysRebuild
	silent bool
	stream bool

	mu         sync.Mutex
	transforms []*commonpb.Transform
	subs       map[chan worldstatestore.TransformChange]struct{}

	cancel  context.CancelFunc
	walkers sync.WaitGroup
}

// New holds the obstacles of `conf`, and starts stepping those with a path along it.
func New(name resource.Name, conf *Config) (*Store, error) {
	ctx, cancel := context.WithCancel(context.Background())
	store := &Store{
		Named:  name.AsNamed(),
		silent: conf.Silent,
		stream: conf.Stream == nil || *conf.Stream,
		subs:   map[chan worldstatestore.TransformChange]struct{}{},
		cancel: cancel,
	}
	now := time.Now()
	for i, o := range conf.Obstacles {
		transform, err := transformOf(o, i)
		if err != nil {
			cancel()
			return nil, err
		}
		if len(o.Path) > 0 {
			at := o.Path[stepAt(now, o.EveryMs, len(o.Path))]
			place(transform, at)
		}
		store.transforms = append(store.transforms, transform)
	}
	for i, o := range conf.Obstacles {
		if len(o.Path) > 0 && o.EveryMs >= MinEveryMs {
			store.walkers.Add(1)
			go store.walk(ctx, i, o.Path, time.Duration(o.EveryMs)*time.Millisecond)
		}
	}
	return store, nil
}

// stepAt is the place along a path of `n` places an obstacle stepping every `everyMs`
// milliseconds is at, at `t`.
func stepAt(t time.Time, everyMs int64, n int) int {
	return int((t.UnixMilli() / everyMs) % int64(n))
}

// nextStep is when the next step after `t` is made: the next whole multiple of `every`
// by the Unix clock.
func nextStep(t time.Time, every time.Duration) time.Time {
	return time.Unix(0, (t.UnixNano()/int64(every)+1)*int64(every))
}

func place(transform *commonpb.Transform, at Vector) {
	pose := transform.GetPoseInObserverFrame().GetPose()
	pose.X, pose.Y, pose.Z = at.X, at.Y, at.Z
}

// walk steps obstacle `i` along `path` until the store is closed.
func (s *Store) walk(ctx context.Context, i int, path []Vector, every time.Duration) {
	defer s.walkers.Done()
	for {
		next := nextStep(time.Now(), every)
		timer := time.NewTimer(time.Until(next))
		select {
		case <-ctx.Done():
			timer.Stop()
			return
		case <-timer.C:
		}
		at := path[stepAt(next, every.Milliseconds(), len(path))]
		s.mu.Lock()
		place(s.transforms[i], at)
		changed := proto.Clone(s.transforms[i]).(*commonpb.Transform)
		s.mu.Unlock()
		s.emit(worldstatestore.TransformChange{
			ChangeType:    pb.TransformChangeType_TRANSFORM_CHANGE_TYPE_UPDATED,
			Transform:     changed,
			UpdatedFields: []string{"pose_in_observer_frame"},
		})
	}
}

// emit sends `change` to every client following the store's changes. A client whose
// queue is full misses it, rather than holding up the store.
func (s *Store) emit(change worldstatestore.TransformChange) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for ch := range s.subs {
		select {
		case ch <- change:
		default:
		}
	}
}

func shape(g Geometry) (*commonpb.Geometry, error) {
	geometry := &commonpb.Geometry{}
	switch g.Type {
	case "box":
		if g.X <= 0 || g.Y <= 0 || g.Z <= 0 {
			return nil, errors.New("a box needs x, y and z above zero")
		}
		geometry.GeometryType = &commonpb.Geometry_Box{
			Box: &commonpb.RectangularPrism{DimsMm: &commonpb.Vector3{X: g.X, Y: g.Y, Z: g.Z}},
		}
	case "sphere":
		if g.R <= 0 {
			return nil, errors.New("a sphere needs r above zero")
		}
		geometry.GeometryType = &commonpb.Geometry_Sphere{Sphere: &commonpb.Sphere{RadiusMm: g.R}}
	case "capsule":
		if g.R <= 0 || g.L < 2*g.R {
			return nil, errors.New("a capsule needs r above zero and l at least twice r")
		}
		geometry.GeometryType = &commonpb.Geometry_Capsule{
			Capsule: &commonpb.Capsule{RadiusMm: g.R, LengthMm: g.L},
		}
	default:
		return nil, fmt.Errorf("geometry type %q is not box, sphere or capsule", g.Type)
	}
	center := &commonpb.Pose{OZ: 1}
	if g.Translation != nil {
		center.X, center.Y, center.Z = g.Translation.X, g.Translation.Y, g.Translation.Z
	}
	geometry.Center = center
	return geometry, nil
}

// metadataOf is the colour and opacity as viam-server's own fake store gives them.
func metadataOf(o Obstacle) *structpb.Struct {
	if o.Color == nil && o.Opacity == nil {
		return nil
	}
	fields := map[string]*structpb.Value{}
	if c := o.Color; c != nil {
		fields["color"] = structpb.NewStructValue(&structpb.Struct{Fields: map[string]*structpb.Value{
			"r": structpb.NewNumberValue(c.R),
			"g": structpb.NewNumberValue(c.G),
			"b": structpb.NewNumberValue(c.B),
		}})
	}
	if o.Opacity != nil {
		fields["opacity"] = structpb.NewNumberValue(*o.Opacity)
	}
	return &structpb.Struct{Fields: fields}
}

func transformOf(o Obstacle, i int) (*commonpb.Transform, error) {
	geometry, err := shape(o.Geometry)
	if err != nil {
		return nil, err
	}
	geometry.Label = o.Name
	parent := o.Parent
	if parent == "" {
		parent = "world"
	}
	pose := &commonpb.Pose{X: o.Translation.X, Y: o.Translation.Y, Z: o.Translation.Z, OZ: 1}
	if o.Orientation != nil {
		pose.OX, pose.OY, pose.OZ, pose.Theta = o.Orientation.OX, o.Orientation.OY, o.Orientation.OZ, o.Orientation.Theta
	}
	return &commonpb.Transform{
		ReferenceFrame: o.Name,
		PoseInObserverFrame: &commonpb.PoseInFrame{
			ReferenceFrame: parent,
			Pose:           pose,
		},
		PhysicalObject: geometry,
		Uuid:           []byte(fmt.Sprintf("obstacle-%d", i)),
		Metadata:       metadataOf(o),
	}, nil
}

// hang waits until the caller gives up, as a store whose source has hung does.
func hang(ctx context.Context) error {
	<-ctx.Done()
	return ctx.Err()
}

// ListUUIDs names every obstacle held.
func (s *Store) ListUUIDs(ctx context.Context, extra map[string]any) ([][]byte, error) {
	if s.silent {
		return nil, hang(ctx)
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	uuids := make([][]byte, 0, len(s.transforms))
	for _, t := range s.transforms {
		uuids = append(uuids, t.Uuid)
	}
	return uuids, nil
}

// GetTransform gives one obstacle's place and shape.
func (s *Store) GetTransform(ctx context.Context, uuid []byte, extra map[string]any) (*commonpb.Transform, error) {
	if s.silent {
		return nil, hang(ctx)
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, t := range s.transforms {
		if string(t.Uuid) == string(uuid) {
			return proto.Clone(t).(*commonpb.Transform), nil
		}
	}
	return nil, fmt.Errorf("no obstacle has the id %q", uuid)
}

// ErrNoStream is what asking a store told not to stream for its changes gives.
var ErrNoStream = errors.New("disrupt:sim:obstacles was configured not to stream its changes")

// StreamTransformChanges sends every step an obstacle makes along its path to the
// caller until it hangs up.
func (s *Store) StreamTransformChanges(ctx context.Context, extra map[string]any) (*worldstatestore.TransformChangeStream, error) {
	if !s.stream {
		return nil, ErrNoStream
	}
	ch := make(chan worldstatestore.TransformChange, subscriberBuffer)
	if s.silent {
		// Opened, and never a change: the store's source has hung.
		return worldstatestore.NewTransformChangeStreamFromChannel(ctx, ch), nil
	}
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

// DoCommand does nothing.
func (s *Store) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	return nil, errors.New("disrupt:sim:obstacles takes no commands")
}

// Close stops every obstacle stepping along its path.
func (s *Store) Close(ctx context.Context) error {
	s.cancel()
	s.walkers.Wait()
	return nil
}
