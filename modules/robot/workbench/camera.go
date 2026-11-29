package workbench

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"image"
	"image/jpeg"
	"runtime"
	"sync"
	"time"

	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/data"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/rimage/transform"
	"go.viam.com/rdk/spatialmath"
	"go.viam.com/rdk/utils"
)

// CameraModel is disrupt:sim:workbench-camera.
var CameraModel = resource.NewModel("disrupt", "sim", "workbench-camera")

// fresh is how long a picture is kept before another is drawn: ten a second at most.
const fresh = 100 * time.Millisecond

func init() {
	resource.RegisterComponent(camera.API, CameraModel, resource.Registration[camera.Camera, *CameraConfig]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (camera.Camera, error) {
			c, err := resource.NativeConfig[*CameraConfig](conf)
			if err != nil {
				return nil, err
			}
			place, err := placeOf(conf)
			if err != nil {
				return nil, err
			}
			return NewCamera(conf.ResourceName(), *c, place), nil
		},
	})
}

// CameraConfig is the camera's attributes. It is where its frame in the configuration
// puts it, which must have the world as its parent.
type CameraConfig struct {
	BenchConfig
	Width   int     `json:"width_px,omitempty"`
	Height  int     `json:"height_px,omitempty"`
	Fx      float64 `json:"fx,omitempty"`
	Fy      float64 `json:"fy,omitempty"`
	Ppx     float64 `json:"ppx,omitempty"`
	Ppy     float64 `json:"ppy,omitempty"`
	Quality int     `json:"quality,omitempty"`
}

// Validate checks the picture's size and depends on the bench.
func (c *CameraConfig) Validate(path string) ([]string, []string, error) {
	if c.Width < 0 || c.Height < 0 || c.Fx < 0 || c.Fy < 0 {
		return nil, nil, errors.New("width_px, height_px, fx and fy cannot be below zero")
	}
	if c.Quality < 0 || c.Quality > 100 {
		return nil, nil, errors.New("quality is from 1 to 100")
	}
	return c.BenchConfig.Validate(path)
}

// placeOf is where a resource's frame in its configuration puts it in the world.
func placeOf(conf resource.Config) (spatialmath.Pose, error) {
	if conf.Frame == nil {
		return nil, fmt.Errorf("%s needs a frame, with the world as its parent, to say where it is", conf.Name)
	}
	if conf.Frame.Parent != "" && conf.Frame.Parent != "world" {
		return nil, fmt.Errorf("%s's frame must have the world as its parent, not %q", conf.Name, conf.Frame.Parent)
	}
	return conf.Frame.Pose()
}

// eyeOf is a camera at `place`: its axes are its frame's.
func eyeOf(place spatialmath.Pose) eye {
	rot := place.Orientation().RotationMatrix()
	return eye{o: place.Point(), x: rot.Col(0), y: rot.Col(1), z: rot.Col(2)}
}

// Camera is the overhead camera.
type Camera struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	bench   string
	lens    lens
	quality int

	mu      sync.Mutex
	painter *painter
	picture []byte
	taken   time.Time
}

// NewCamera is a camera of `conf`'s size and lens at `place`: 640 × 480, fx = fy = 540 and
// its principal point in the middle unless given.
func NewCamera(name resource.Name, conf CameraConfig, place spatialmath.Pose) *Camera {
	l := lens{w: conf.Width, h: conf.Height, fx: conf.Fx, fy: conf.Fy, cx: conf.Ppx, cy: conf.Ppy}
	if l.w == 0 {
		l.w = 640
	}
	if l.h == 0 {
		l.h = 480
	}
	if l.fx == 0 {
		l.fx = 540
	}
	if l.fy == 0 {
		l.fy = l.fx
	}
	if l.cx == 0 {
		l.cx = float64(l.w) / 2
	}
	if l.cy == 0 {
		l.cy = float64(l.h) / 2
	}
	quality := conf.Quality
	if quality == 0 {
		quality = 85
	}
	return &Camera{Named: name.AsNamed(), bench: conf.bench(), lens: l, quality: quality,
		painter: &painter{lens: l, eye: eyeOf(place)}}
}

// painter draws pictures of the cell through one lens from one place, keeping the part
// that never moves from one picture to the next until something falls or is put back.
type painter struct {
	lens  lens
	eye   eye
	still *canvas
	key   string
}

// inBands runs `draw` on bands of the canvas's rows, one per core.
func inBands(cv *canvas, draw func(band *canvas)) {
	bands := min(8, runtime.NumCPU())
	var wg sync.WaitGroup
	for k := 0; k < bands; k++ {
		band := *cv
		band.y0 = k * cv.h / bands
		band.y1 = (k+1)*cv.h/bands - 1
		wg.Add(1)
		go func() {
			defer wg.Done()
			draw(&band)
		}()
	}
	wg.Wait()
}

// paint draws the cell as `v` has it.
func (p *painter) paint(v view) image.Image {
	c := newCell(v)
	if key := stillKey(&v.w); p.still == nil || p.key != key {
		still := newCanvas(p.lens, p.eye, sky)
		still.world = make([]float32, 3*still.w*still.h)
		still.shade = make([]float32, still.w*still.h)
		for i := range still.shade {
			still.shade[i] = -1
		}
		inBands(still, c.drawStill)
		p.still, p.key = still, key
	}
	cv := &canvas{l: p.lens, e: p.eye, w: p.still.w, h: p.still.h, y1: p.still.h - 1,
		colour: append([]float32(nil), p.still.colour...), depth: append([]float32(nil), p.still.depth...)}
	inBands(cv, func(band *canvas) {
		c.shadeMoving(band, p.still)
		c.drawMoving(band)
	})
	return cv.image()
}

// Images takes one JPEG picture of the cell, drawn afresh at most ten times a second.
func (c *Camera) Images(
	ctx context.Context,
	filterSourceNames []string,
	extra map[string]interface{},
) ([]camera.NamedImage, resource.ResponseMetadata, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.picture == nil || time.Since(c.taken) >= fresh {
		b, err := benchNamed(c.bench)
		if err != nil {
			return nil, resource.ResponseMetadata{}, err
		}
		v := b.look()
		var encoded bytes.Buffer
		if err := jpeg.Encode(&encoded, c.painter.paint(v), &jpeg.Options{Quality: c.quality}); err != nil {
			return nil, resource.ResponseMetadata{}, err
		}
		c.picture, c.taken = encoded.Bytes(), v.at
	}
	named, err := camera.NamedImageFromBytes(c.picture, "", utils.MimeTypeJPEG, data.Annotations{})
	if err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	return []camera.NamedImage{named}, resource.ResponseMetadata{CapturedAt: c.taken}, nil
}

// NextPointCloud is not offered: the camera sees no depth.
func (c *Camera) NextPointCloud(ctx context.Context, extra map[string]interface{}) (pointcloud.PointCloud, error) {
	return nil, errors.New("the bench camera gives no point clouds")
}

// Properties says it gives JPEG pictures through a pinhole with these intrinsics and no
// distortion.
func (c *Camera) Properties(ctx context.Context) (camera.Properties, error) {
	return camera.Properties{
		ImageType: camera.ColorStream,
		MimeTypes: []string{utils.MimeTypeJPEG},
		IntrinsicParams: &transform.PinholeCameraIntrinsics{
			Width: c.lens.w, Height: c.lens.h,
			Fx: c.lens.fx, Fy: c.lens.fy, Ppx: c.lens.cx, Ppy: c.lens.cy,
		},
	}, nil
}

// Geometries is empty: the camera has no shape.
func (c *Camera) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	return nil, nil
}
