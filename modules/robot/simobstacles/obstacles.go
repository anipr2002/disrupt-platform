// Package simobstacles is a world state store that holds the obstacles its
// configuration gives it: model disrupt:sim:obstacles.
//
// A world state store is how a module tells viam-server's clients about things in the
// world that are not parts of the machine: shapes a camera saw, a shelf mapped once.
// viam-server's own fake store moves and resizes its shapes as it runs, so nothing can
// be placed where a test needs it. This one holds still, in the frame it is told, and
// can be told to fall silent, as a store whose source has hung does, so a client's
// handling of a store that never answers can be tried with no hardware.
//
// Configuration:
//
//	{
//	  "obstacles": [
//	    { "name": "wall", "parent": "world",
//	      "translation": { "x": 0, "y": 300, "z": 400 },
//	      "orientation": { "o_x": 0, "o_y": 0, "o_z": 1, "theta": 90 },
//	      "geometry": { "type": "box", "x": 300, "y": 40, "z": 300,
//	                    "translation": { "x": 0, "y": 0, "z": 0 } } }
//	  ],
//	  "silent": false
//	}
//
// Sizes and places are in millimetres, the orientation is viam's orientation vector in
// degrees, and the geometry's own translation places its centre in the obstacle's
// frame, as a part's geometry does in viam-server's configuration. Geometry types are
// box (x, y, z), sphere (r) and capsule (r, l). With "silent", every call waits until
// its caller gives up.
package simobstacles

import (
	"context"
	"errors"
	"fmt"

	commonpb "go.viam.com/api/common/v1"

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/worldstatestore"
)

// Model is disrupt:sim:obstacles.
var Model = resource.NewModel("disrupt", "sim", "obstacles")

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

// Obstacle is one thing the store holds.
type Obstacle struct {
	Name        string       `json:"name"`
	Parent      string       `json:"parent,omitempty"`
	Translation Vector       `json:"translation"`
	Orientation *Orientation `json:"orientation,omitempty"`
	Geometry    Geometry     `json:"geometry"`
}

// Config is the store's configuration.
type Config struct {
	Obstacles []Obstacle `json:"obstacles"`
	Silent    bool       `json:"silent,omitempty"`
}

// Validate refuses an obstacle with no name, two with one name, and a shape that is
// not a box, sphere or capsule of some size.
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
	}
	return nil, nil, nil
}

// Store is the world state store.
type Store struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	transforms []*commonpb.Transform
	silent     bool
}

// New holds the obstacles of `conf`.
func New(name resource.Name, conf *Config) (*Store, error) {
	store := &Store{Named: name.AsNamed(), silent: conf.Silent}
	for i, o := range conf.Obstacles {
		transform, err := transformOf(o, i)
		if err != nil {
			return nil, err
		}
		store.transforms = append(store.transforms, transform)
	}
	return store, nil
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
	for _, t := range s.transforms {
		if string(t.Uuid) == string(uuid) {
			return t, nil
		}
	}
	return nil, fmt.Errorf("no obstacle has the id %q", uuid)
}

// StreamTransformChanges never sends a change, since nothing held ever moves.
func (s *Store) StreamTransformChanges(ctx context.Context, extra map[string]any) (*worldstatestore.TransformChangeStream, error) {
	return worldstatestore.NewTransformChangeStreamFromChannel(ctx, make(chan worldstatestore.TransformChange)), nil
}

// DoCommand does nothing.
func (s *Store) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	return nil, errors.New("disrupt:sim:obstacles takes no commands")
}
