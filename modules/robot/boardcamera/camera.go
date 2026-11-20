// Package boardcamera is a camera that sees a checkerboard through a lens it knows
// exactly: model disrupt:sim:boardcamera.
//
// Calibrating a camera means finding its lens and where it is from pictures of a
// board. To check a calibration, the truth must be known, so this camera draws each
// picture through a pinhole with the Brown–Conrady distortion its configuration gives
// ("lens"), from the place in the world its configuration gives ("place"), which need
// not be what the configuration's own "intrinsic_parameters", "distortion_parameters"
// and frame say. Those it reports as viam-server's webcam does, so a calibration that
// writes them changes what it reports and not what it sees.
//
// The board is either waved in front of the camera, as a person does to calibrate its
// lens, stepping through "waving" (poses in the camera's own frame) every
// "period_ms" milliseconds, at whole multiples of it by the Unix clock; or put down at
// rest in the world ("rest"), as it is to find where the camera is. DoCommand
// {"put_down": true} puts it down, {"pick_up": true} waves it again. It starts waving
// when there is anything to wave.
//
// Configuration:
//
//	{
//	  "width_px": 640, "height_px": 480,
//	  "lens": { "fx": 600, "fy": 598, "ppx": 322, "ppy": 237,
//	            "rk1": -0.2, "rk2": 0.06, "rk3": 0, "tp1": 0.001, "tp2": -0.0005 },
//	  "place": { "translation": { "x": 0, "y": -400, "z": 900 },
//	             "orientation": { "o_x": 0, "o_y": 0.4, "o_z": -1, "theta": 0 } },
//	  "board": { "columns": 9, "rows": 6, "square_mm": 25 },
//	  "waving": [ { "translation": { "x": -100, "y": -60, "z": 500 },
//	                "orientation": { "o_x": 0, "o_y": 0.2, "o_z": -1, "theta": 10 } } ],
//	  "period_ms": 600,
//	  "rest": { "translation": { "x": -100, "y": -60, "z": 0 } },
//	  "intrinsic_parameters": { "width_px": 640, "height_px": 480,
//	                            "fx": 500, "fy": 500, "ppx": 320, "ppy": 240 },
//	  "distortion_parameters": { "rk1": 0, "rk2": 0, "rk3": 0, "tp1": 0, "tp2": 0 }
//	}
//
// Lengths are in millimetres, orientations are viam's orientation vector in degrees.
// The camera's frame has x right, y down and z out along its axis, as every camera's
// in viam-server.
package boardcamera

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"image/jpeg"
	"sync"
	"time"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/data"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/rimage/transform"
	"go.viam.com/rdk/spatialmath"
	"go.viam.com/rdk/utils"
)

// Model is disrupt:sim:boardcamera.
var Model = resource.NewModel("disrupt", "sim", "boardcamera")

// minPeriodMs is the shortest a board is held still while waved: long enough for a
// picture or two of each pose.
const minPeriodMs = 100

func init() {
	resource.RegisterComponent(camera.API, Model, resource.Registration[camera.Camera, *Config]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (camera.Camera, error) {
			c, err := resource.NativeConfig[*Config](conf)
			if err != nil {
				return nil, err
			}
			return New(conf.ResourceName(), *c, time.Now)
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

// Pose is a place: a translation, and an orientation that defaults to none.
type Pose struct {
	Translation Vector       `json:"translation"`
	Orientation *Orientation `json:"orientation,omitempty"`
}

// Pose is the place as viam's spatial maths takes it.
func (p Pose) Pose() spatialmath.Pose {
	at := r3.Vector{X: p.Translation.X, Y: p.Translation.Y, Z: p.Translation.Z}
	if p.Orientation == nil {
		return spatialmath.NewPoseFromPoint(at)
	}
	o := p.Orientation
	return spatialmath.NewPose(at, &spatialmath.OrientationVectorDegrees{OX: o.OX, OY: o.OY, OZ: o.OZ, Theta: o.Theta})
}

// Config is the camera's attributes.
type Config struct {
	Width    int    `json:"width_px,omitempty"`
	Height   int    `json:"height_px,omitempty"`
	Lens     Lens   `json:"lens"`
	Place    Pose   `json:"place"`
	Board    Board  `json:"board"`
	Waving   []Pose `json:"waving,omitempty"`
	PeriodMs int64  `json:"period_ms,omitempty"`
	Rest     *Pose  `json:"rest,omitempty"`
	Quality  int    `json:"quality,omitempty"`
	// What it reports, as viam-server's webcam does; neither changes what it sees.
	Intrinsics *transform.PinholeCameraIntrinsics `json:"intrinsic_parameters,omitempty"`
	Distortion *transform.BrownConrady            `json:"distortion_parameters,omitempty"`
}

// Validate checks the attributes.
func (c *Config) Validate(path string) ([]string, []string, error) {
	switch {
	case c.Width < 0 || c.Height < 0:
		return nil, nil, errors.New("width_px and height_px must not be negative")
	case c.Lens.Fx <= 0 || c.Lens.Fy <= 0:
		return nil, nil, errors.New("the lens needs focal lengths fx and fy above zero")
	case c.Board.Columns < 3 || c.Board.Rows < 3 || c.Board.SquareMM <= 0:
		return nil, nil, errors.New("the board needs at least 3 × 3 inner corners and a square_mm above zero")
	case len(c.Waving) == 0 && c.Rest == nil:
		return nil, nil, errors.New("give the board somewhere to be: waving, rest or both")
	case c.PeriodMs != 0 && c.PeriodMs < minPeriodMs:
		return nil, nil, fmt.Errorf("period_ms must be at least %d", minPeriodMs)
	case c.Quality < 0 || c.Quality > 100:
		return nil, nil, errors.New("quality must be from 1 to 100")
	}
	return nil, nil, nil
}

// Camera is the camera.
type Camera struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	conf  Config
	rays  *Rays
	place spatialmath.Pose
	now   func() time.Time

	mu   sync.Mutex
	down bool
}

// New makes a camera that reads the time from `now`. A zero size is 640 × 480, a zero
// period 600 ms, and a zero quality 95, so the JPEG blurs no corner.
func New(name resource.Name, conf Config, now func() time.Time) (*Camera, error) {
	if conf.Width == 0 {
		conf.Width = 640
	}
	if conf.Height == 0 {
		conf.Height = 480
	}
	if conf.PeriodMs == 0 {
		conf.PeriodMs = 600
	}
	if conf.Quality == 0 {
		conf.Quality = 95
	}
	return &Camera{
		Named: name.AsNamed(),
		conf:  conf,
		rays:  NewRays(conf.Lens, conf.Width, conf.Height),
		place: conf.Place.Pose(),
		now:   now,
		down:  len(conf.Waving) == 0,
	}, nil
}

// BoardInCamera is where the board is in the camera's frame at `at`: one of the poses
// it is waved through, or where it rests, seen from where the camera truly is.
func (c *Camera) BoardInCamera(at time.Time) spatialmath.Pose {
	c.mu.Lock()
	down := c.down
	c.mu.Unlock()
	if down {
		if c.conf.Rest == nil {
			return nil
		}
		return spatialmath.PoseBetween(c.place, c.conf.Rest.Pose())
	}
	step := at.UnixMilli() / c.conf.PeriodMs
	return c.conf.Waving[int(step%int64(len(c.conf.Waving)))].Pose()
}

// Images takes one JPEG picture of the board as it is now. Its one sensor has no
// name, like viam-server's own fake camera.
func (c *Camera) Images(
	ctx context.Context,
	filterSourceNames []string,
	extra map[string]interface{},
) ([]camera.NamedImage, resource.ResponseMetadata, error) {
	taken := c.now()
	var encoded bytes.Buffer
	picture := c.rays.Draw(c.conf.Board, c.BoardInCamera(taken))
	if err := jpeg.Encode(&encoded, picture, &jpeg.Options{Quality: c.conf.Quality}); err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	named, err := camera.NamedImageFromBytes(encoded.Bytes(), "", utils.MimeTypeJPEG, data.Annotations{})
	if err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	return []camera.NamedImage{named}, resource.ResponseMetadata{CapturedAt: taken}, nil
}

// DoCommand puts the board down at rest ({"put_down": true}) or picks it up to wave
// it again ({"pick_up": true}), and says where it is: {"board": "rest"} or "waving".
func (c *Camera) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if down, ok := cmd["put_down"].(bool); ok && down {
		if c.conf.Rest == nil {
			return nil, errors.New("the board has nowhere to rest: give the camera a rest pose")
		}
		c.down = true
	}
	if up, ok := cmd["pick_up"].(bool); ok && up {
		if len(c.conf.Waving) == 0 {
			return nil, errors.New("the board has no poses to be waved through")
		}
		c.down = false
	}
	if c.down {
		return map[string]interface{}{"board": "rest"}, nil
	}
	return map[string]interface{}{"board": "waving"}, nil
}

// NextPointCloud is not offered: the camera sees no depth.
func (c *Camera) NextPointCloud(ctx context.Context, extra map[string]interface{}) (pointcloud.PointCloud, error) {
	return nil, errors.New("the board camera gives no point clouds")
}

// Properties says it gives JPEG pictures, with the intrinsics and distortion its
// configuration gives it, if any.
func (c *Camera) Properties(ctx context.Context) (camera.Properties, error) {
	props := camera.Properties{
		SupportsPCD:     false,
		ImageType:       camera.ColorStream,
		MimeTypes:       []string{utils.MimeTypeJPEG},
		IntrinsicParams: c.conf.Intrinsics,
	}
	if c.conf.Distortion != nil {
		props.DistortionParams = c.conf.Distortion
	}
	return props, nil
}

// Geometries is empty: the camera has no shape.
func (c *Camera) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	return nil, nil
}
