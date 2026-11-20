// Package simsegments is a vision service that finds the objects its configuration
// gives it in a camera's view: model disrupt:sim:segments.
//
// A 3D segmenter answers GetObjectPointClouds with the objects it found in a camera's
// point cloud, each as its own points and a box around them with a label. viam-server
// 1.16 has none built in (obstacles_pointcloud and the others are modules now, and
// mlmodel cannot be one), so nothing on a fake machine gives segments. This one holds
// fixed objects, in the camera's frame, and answers with them whatever the camera
// sees, so a client's handling of segments can be tried with no hardware. DoCommand
// replaces them, as an object moving would.
//
// Configuration:
//
//	{
//	  "camera_name": "cam",
//	  "objects": [
//	    { "label": "crate",
//	      "translation": { "x": 0, "y": 0, "z": 600 },
//	      "orientation": { "o_x": 0, "o_y": 0, "o_z": 1, "theta": 30 },
//	      "box": { "x": 200, "y": 150, "z": 100 },
//	      "spacing": 10, "color": "#c2410c" }
//	  ]
//	}
//
// Places and sizes are in millimetres in the camera's frame, and the orientation is
// viam's orientation vector in degrees. Each object's points cover its box's faces,
// spacing millimetres apart (10 when not given), coloured when color is given, and
// are sent in metres, as every point cloud is. camera_name is the camera the service
// is for; it is never read, so the service needs nothing from it.
//
// DoCommand {"objects": [...]} replaces the objects with those given, in the same
// form, and answers {"objects": n}.
package simsegments

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"image/color"
	"math"
	"strconv"
	"strings"
	"sync"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/vision"
	"go.viam.com/rdk/spatialmath"
	viz "go.viam.com/rdk/vision"
	"go.viam.com/rdk/vision/classification"
	"go.viam.com/rdk/vision/detection3d"
	"go.viam.com/rdk/vision/objectdetection"
	"go.viam.com/rdk/vision/viscapture"
)

// Model is disrupt:sim:segments.
var Model = resource.NewModel("disrupt", "sim", "segments")

// mostPoints is the most points one object may have, so a mistyped spacing cannot
// make the service build a cloud larger than any camera's.
const mostPoints = 1_000_000

func init() {
	resource.RegisterService(vision.API, Model, resource.Registration[vision.Service, *Config]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (vision.Service, error) {
			native, err := resource.NativeConfig[*Config](conf)
			if err != nil {
				return nil, err
			}
			return New(conf.ResourceName(), native)
		},
	})
}

// Vector is a translation, or a box's size, in millimetres.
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

// Object is one thing the service finds.
type Object struct {
	Label       string       `json:"label"`
	Translation Vector       `json:"translation"`
	Orientation *Orientation `json:"orientation,omitempty"`
	Box         Vector       `json:"box"`
	Spacing     float64      `json:"spacing,omitempty"`
	Color       string       `json:"color,omitempty"`
}

// Config is the service's configuration.
type Config struct {
	CameraName string   `json:"camera_name"`
	Objects    []Object `json:"objects"`
}

// Validate refuses a box with no size, a spacing below zero, an object of more than
// a million points, and a colour that is not #rrggbb.
func (c *Config) Validate(path string) ([]string, []string, error) {
	if _, err := build(c.Objects); err != nil {
		return nil, nil, fmt.Errorf("%s: %w", path, err)
	}
	return nil, nil, nil
}

// Service is the vision service.
type Service struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	camera string

	mu      sync.Mutex
	objects []*viz.Object
}

// New holds the objects of conf.
func New(name resource.Name, conf *Config) (*Service, error) {
	objects, err := build(conf.Objects)
	if err != nil {
		return nil, err
	}
	return &Service{Named: name.AsNamed(), camera: conf.CameraName, objects: objects}, nil
}

func build(given []Object) ([]*viz.Object, error) {
	objects := make([]*viz.Object, 0, len(given))
	for i, o := range given {
		object, err := objectOf(o)
		if err != nil {
			return nil, fmt.Errorf("object %d (%s): %w", i, o.Label, err)
		}
		objects = append(objects, object)
	}
	return objects, nil
}

func objectOf(o Object) (*viz.Object, error) {
	if o.Box.X <= 0 || o.Box.Y <= 0 || o.Box.Z <= 0 {
		return nil, errors.New("a box needs x, y and z above zero")
	}
	spacing := o.Spacing
	if spacing == 0 {
		spacing = 10
	}
	if spacing < 0 {
		return nil, errors.New("spacing must be above zero")
	}
	data := pointcloud.NewBasicData()
	if o.Color != "" {
		c, err := parseColour(o.Color)
		if err != nil {
			return nil, err
		}
		data = pointcloud.NewColoredData(c)
	}
	var orientation spatialmath.Orientation = spatialmath.NewZeroOrientation()
	if o.Orientation != nil {
		orientation = &spatialmath.OrientationVectorDegrees{
			OX: o.Orientation.OX, OY: o.Orientation.OY, OZ: o.Orientation.OZ, Theta: o.Orientation.Theta,
		}
	}
	pose := spatialmath.NewPose(r3.Vector{X: o.Translation.X, Y: o.Translation.Y, Z: o.Translation.Z}, orientation)
	size := r3.Vector{X: o.Box.X, Y: o.Box.Y, Z: o.Box.Z}
	box, err := spatialmath.NewBox(pose, size, o.Label)
	if err != nil {
		return nil, err
	}
	if n := facePoints(size, spacing); n > mostPoints {
		return nil, fmt.Errorf("%.0f points, more than %d; space them further apart", n, mostPoints)
	}
	local := faces(size, spacing)
	cloud := pointcloud.NewBasicPointCloud(len(local))
	for _, p := range local {
		at := spatialmath.Compose(pose, spatialmath.NewPoseFromPoint(p)).Point()
		if err := cloud.Set(at, data); err != nil {
			return nil, err
		}
	}
	return &viz.Object{PointCloud: cloud, Geometry: box}, nil
}

// steps gives the places along an edge of length, spacing apart or a little less, so
// both ends are included.
func steps(length, spacing float64) []float64 {
	n := int(math.Ceil(length / spacing))
	out := make([]float64, 0, n+1)
	for i := 0; i <= n; i++ {
		out = append(out, -length/2+length*float64(i)/float64(n))
	}
	return out
}

// facePoints counts the points faces gives, without making them: the grid, less the
// part of it inside the box.
func facePoints(size r3.Vector, spacing float64) float64 {
	count := func(length float64) float64 { return math.Ceil(length/spacing) + 1 }
	inside := func(n float64) float64 { return math.Max(n-2, 0) }
	nx, ny, nz := count(size.X), count(size.Y), count(size.Z)
	return nx*ny*nz - inside(nx)*inside(ny)*inside(nz)
}

// faces gives points over the six faces of a box of size, centred on the origin,
// spacing apart, corners and edges included once.
func faces(size r3.Vector, spacing float64) []r3.Vector {
	xs, ys, zs := steps(size.X, spacing), steps(size.Y, spacing), steps(size.Z, spacing)
	onFace := func(i, n int) bool { return i == 0 || i == n-1 }
	var points []r3.Vector
	for i, x := range xs {
		for j, y := range ys {
			if onFace(i, len(xs)) || onFace(j, len(ys)) {
				for _, z := range zs {
					points = append(points, r3.Vector{X: x, Y: y, Z: z})
				}
				continue
			}
			// Inside along x and y, only the top and bottom faces have points.
			points = append(points, r3.Vector{X: x, Y: y, Z: zs[0]})
			if len(zs) > 1 {
				points = append(points, r3.Vector{X: x, Y: y, Z: zs[len(zs)-1]})
			}
		}
	}
	return points
}

func parseColour(hex string) (color.NRGBA, error) {
	digits := strings.TrimPrefix(hex, "#")
	value, err := strconv.ParseUint(digits, 16, 32)
	if len(digits) != 6 || err != nil {
		return color.NRGBA{}, fmt.Errorf("color %q is not #rrggbb", hex)
	}
	return color.NRGBA{R: uint8(value >> 16), G: uint8(value >> 8), B: uint8(value), A: 255}, nil
}

var errNotADetector = errors.New("disrupt:sim:segments finds objects in 3D only; it has no detections or classifications")

// GetObjectPointClouds gives every object held, whichever camera is named.
func (s *Service) GetObjectPointClouds(ctx context.Context, cameraName string, extra map[string]interface{}) ([]*viz.Object, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return append([]*viz.Object(nil), s.objects...), nil
}

// GetProperties says the service finds objects in 3D, for the camera it is for.
func (s *Service) GetProperties(ctx context.Context, extra map[string]interface{}) (*vision.Properties, error) {
	props := &vision.Properties{ObjectPCDsSupported: true}
	if s.camera != "" {
		camera := s.camera
		props.DefaultCamera = &camera
	}
	return props, nil
}

// CaptureAllFromCamera gives the objects when asked for them, and refuses to give a
// picture, detections or classifications, which it has none of.
func (s *Service) CaptureAllFromCamera(
	ctx context.Context,
	cameraName string,
	opts viscapture.CaptureOptions,
	extra map[string]interface{},
) (viscapture.VisCapture, error) {
	if opts.ReturnImage || opts.ReturnDetections || opts.ReturnClassifications || opts.ReturnDetections3D {
		return viscapture.VisCapture{}, errNotADetector
	}
	objects, err := s.GetObjectPointClouds(ctx, cameraName, extra)
	return viscapture.VisCapture{Objects: objects}, err
}

// DetectionsFromCamera is not something it does.
func (s *Service) DetectionsFromCamera(ctx context.Context, cameraName string, extra map[string]interface{}) ([]objectdetection.Detection, error) {
	return nil, errNotADetector
}

// Detections is not something it does.
func (s *Service) Detections(ctx context.Context, img *camera.NamedImage, extra map[string]interface{}) ([]objectdetection.Detection, error) {
	return nil, errNotADetector
}

// ClassificationsFromCamera is not something it does.
func (s *Service) ClassificationsFromCamera(
	ctx context.Context, cameraName string, n int, extra map[string]interface{},
) (classification.Classifications, error) {
	return nil, errNotADetector
}

// Classifications is not something it does.
func (s *Service) Classifications(
	ctx context.Context, img *camera.NamedImage, n int, extra map[string]interface{},
) (classification.Classifications, error) {
	return nil, errNotADetector
}

// GetDetections3D is not something it does: its objects come as point clouds only.
func (s *Service) GetDetections3D(ctx context.Context, cameraName string, extra map[string]interface{}) ([]*detection3d.Detection, error) {
	return nil, errors.New("disrupt:sim:segments gives its objects through GetObjectPointClouds only")
}

// DoCommand replaces the objects held with {"objects": [...]}.
func (s *Service) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	given, ok := cmd["objects"]
	if !ok {
		return nil, errors.New(`disrupt:sim:segments takes only {"objects": [...]}`)
	}
	raw, err := json.Marshal(given)
	if err != nil {
		return nil, err
	}
	var objects []Object
	if err := json.Unmarshal(raw, &objects); err != nil {
		return nil, fmt.Errorf("objects: %w", err)
	}
	built, err := build(objects)
	if err != nil {
		return nil, err
	}
	s.mu.Lock()
	s.objects = built
	s.mu.Unlock()
	return map[string]interface{}{"objects": len(built)}, nil
}
