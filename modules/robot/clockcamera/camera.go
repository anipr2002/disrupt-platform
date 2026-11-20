// Package clockcamera is a camera whose every picture shows when it was taken: model
// disrupt:sim:clockcamera.
//
// Each picture carries the moment it was taken twice: as a code of black and white
// cells that a program reads back exactly (see Draw and Read), and in the camera's
// answer as its capture time. A program showing the picture can therefore check that
// the time it puts beside it is the camera's own, and that the picture it shows for a
// moment is the one taken then, needing no hardware. `latency_ms` holds each answer
// back after the picture is taken, as a real camera's exposure and readout do, so the
// capture time and the time the answer arrives differ by a known amount.
package clockcamera

import (
	"bytes"
	"context"
	"errors"
	"image/jpeg"
	"time"

	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/data"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
	"go.viam.com/rdk/utils"
)

// Model is disrupt:sim:clockcamera.
var Model = resource.NewModel("disrupt", "sim", "clockcamera")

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
			return New(conf.ResourceName(), *c, time.Now), nil
		},
	})
}

// Config is the camera's attributes.
type Config struct {
	Width     int `json:"width,omitempty"`
	Height    int `json:"height,omitempty"`
	LatencyMS int `json:"latency_ms,omitempty"`
	Quality   int `json:"quality,omitempty"`
}

// Validate checks the attributes. A picture must be big enough for its code.
func (c *Config) Validate(path string) ([]string, []string, error) {
	switch {
	case c.Width < 0 || c.Height < 0:
		return nil, nil, errors.New("width and height must not be negative")
	case (c.Width > 0 && c.Width < 4*Columns) || (c.Height > 0 && c.Height < 8*Rows):
		return nil, nil, errors.New("the picture is too small to hold the code of its time")
	case c.LatencyMS < 0:
		return nil, nil, errors.New("latency_ms must not be negative")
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
	width, height int
	latency       time.Duration
	quality       int
	now           func() time.Time
}

// New makes a camera that reads the time from `now`. A zero size is 640 × 480, and a
// zero quality is JPEG's 75.
func New(name resource.Name, conf Config, now func() time.Time) *Camera {
	c := &Camera{
		Named:   name.AsNamed(),
		width:   conf.Width,
		height:  conf.Height,
		latency: time.Duration(conf.LatencyMS) * time.Millisecond,
		quality: conf.Quality,
		now:     now,
	}
	if c.width == 0 {
		c.width = 640
	}
	if c.height == 0 {
		c.height = 480
	}
	if c.quality == 0 {
		c.quality = jpeg.DefaultQuality
	}
	return c
}

// Images takes one JPEG picture, showing the time it was taken, and answers with it
// `latency_ms` later. Its one sensor has no name, like viam-server's own fake camera.
func (c *Camera) Images(
	ctx context.Context,
	filterSourceNames []string,
	extra map[string]interface{},
) ([]camera.NamedImage, resource.ResponseMetadata, error) {
	taken := c.now()
	var encoded bytes.Buffer
	if err := jpeg.Encode(&encoded, Draw(taken, c.width, c.height), &jpeg.Options{Quality: c.quality}); err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	if wait := c.latency - c.now().Sub(taken); wait > 0 {
		select {
		case <-ctx.Done():
			return nil, resource.ResponseMetadata{}, ctx.Err()
		case <-time.After(wait):
		}
	}
	picture, err := camera.NamedImageFromBytes(encoded.Bytes(), "", utils.MimeTypeJPEG, data.Annotations{})
	if err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	return []camera.NamedImage{picture}, resource.ResponseMetadata{CapturedAt: taken}, nil
}

// NextPointCloud is not offered: the camera sees no depth.
func (c *Camera) NextPointCloud(ctx context.Context, extra map[string]interface{}) (pointcloud.PointCloud, error) {
	return nil, errors.New("the clock camera gives no point clouds")
}

// Properties says it gives JPEG colour pictures and no point clouds.
func (c *Camera) Properties(ctx context.Context) (camera.Properties, error) {
	return camera.Properties{
		SupportsPCD: false,
		ImageType:   camera.ColorStream,
		MimeTypes:   []string{utils.MimeTypeJPEG},
	}, nil
}

// Geometries is empty: the camera has no shape.
func (c *Camera) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	return nil, nil
}
