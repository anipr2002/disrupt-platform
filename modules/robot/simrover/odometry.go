package simrover

import (
	"context"
	"errors"
	"fmt"
	"math"

	"github.com/golang/geo/r3"
	geo "github.com/kellydunn/golang-geo"
	"go.viam.com/rdk/components/base"
	"go.viam.com/rdk/components/movementsensor"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// OdometryModel is disrupt:sim:odometry.
var OdometryModel = resource.NewModel("disrupt", "sim", "odometry")

// GPS is where a rover read as a GPS starts on the Earth, and which way it faces.
type GPS struct {
	Lat float64 `json:"lat"`
	Lng float64 `json:"lng"`
	// HeadingDeg is the compass heading it starts facing: 0 north, 90 east.
	HeadingDeg float64 `json:"heading_deg,omitempty"`
}

// OdometryConfig names the simulated base to report on, and how.
type OdometryConfig struct {
	// Base is a disrupt:sim:base.
	Base string `json:"base"`
	// GPS, when given, makes it report as a GPS does: a latitude and longitude and a
	// compass heading, and no orientation. Otherwise it reports as viam-server's
	// wheeled odometry does.
	GPS *GPS `json:"gps,omitempty"`
}

// Validate needs the base.
func (c *OdometryConfig) Validate(path string) ([]string, []string, error) {
	if c.Base == "" {
		return nil, nil, resource.NewConfigValidationFieldRequiredError(path, "base")
	}
	return []string{c.Base}, nil, nil
}

func init() {
	resource.RegisterComponent(movementsensor.API, OdometryModel,
		resource.Registration[movementsensor.MovementSensor, *OdometryConfig]{
			Constructor: func(
				ctx context.Context,
				deps resource.Dependencies,
				conf resource.Config,
				logger logging.Logger,
			) (movementsensor.MovementSensor, error) {
				c, err := resource.NativeConfig[*OdometryConfig](conf)
				if err != nil {
					return nil, err
				}
				b, err := base.FromDependencies(deps, c.Base)
				if err != nil {
					return nil, err
				}
				return NewOdometry(conf.ResourceName(), c.GPS, func(ctx context.Context) (Pose, Twist, error) {
					return askPose(ctx, b)
				}), nil
			},
		})
}

// askPose asks a simulated base, which may be in another process, where it is.
func askPose(ctx context.Context, b base.Base) (Pose, Twist, error) {
	reply, err := b.DoCommand(ctx, map[string]interface{}{"pose": true})
	if err != nil {
		return Pose{}, Twist{}, err
	}
	number := func(key string) (float64, error) {
		v, ok := reply[key].(float64)
		if !ok {
			return 0, fmt.Errorf("the base's answer has no %s", key)
		}
		return v, nil
	}
	var p Pose
	var t Twist
	var theta float64
	for key, into := range map[string]*float64{
		"x_mm": &p.X, "y_mm": &p.Y, "theta_deg": &theta,
		"linear_mm_per_sec": &t.Linear, "angular_degs_per_sec": &t.Angular,
	} {
		v, err := number(key)
		if err != nil {
			return Pose{}, Twist{}, err
		}
		*into = v
	}
	p.Theta = theta * math.Pi / 180
	return p, t, nil
}

// Odometry is the simulated movement sensor.
type Odometry struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	gps  *GPS
	pose func(ctx context.Context) (Pose, Twist, error)
}

// NewOdometry reports where `pose` says the base is: as a GPS from `gps`, or as wheeled
// odometry when `gps` is nil.
func NewOdometry(
	name resource.Name,
	gps *GPS,
	pose func(ctx context.Context) (Pose, Twist, error),
) *Odometry {
	return &Odometry{Named: name.AsNamed(), gps: gps, pose: pose}
}

// earthRadiusKm is the radius golang-geo, which viam-server uses, takes for the Earth.
const earthRadiusKm = 6371.0

// Position is where the base is. As wheeled odometry, it is viam-server's own
// encoding: a point that far and in that direction from latitude 0, longitude 0, its
// y metres towards north and x towards east. As a GPS, it is the same from where the
// rover started, turned by the heading it started facing.
func (o *Odometry) Position(ctx context.Context, extra map[string]interface{}) (*geo.Point, float64, error) {
	p, _, err := o.pose(ctx)
	if err != nil {
		return nil, 0, err
	}
	east, north := p.X/1000, p.Y/1000
	origin := geo.NewPoint(0, 0)
	if o.gps != nil {
		// Its start frame's y is the heading it faced; east is that turned 90°.
		h := o.gps.HeadingDeg * math.Pi / 180
		east, north = p.X/1000*math.Cos(h)+p.Y/1000*math.Sin(h), -p.X/1000*math.Sin(h)+p.Y/1000*math.Cos(h)
		origin = geo.NewPoint(o.gps.Lat, o.gps.Lng)
	}
	distance := math.Hypot(east, north)
	bearing := math.Atan2(east, north) * 180 / math.Pi
	return origin.PointAtDistanceAndBearing(distance/1000, bearing), 0, nil
}

// Orientation is its heading as wheeled odometry gives it: a turn about z of theta
// radians. A GPS gives none.
func (o *Odometry) Orientation(ctx context.Context, extra map[string]interface{}) (spatialmath.Orientation, error) {
	if o.gps != nil {
		return nil, movementsensor.ErrMethodUnimplementedOrientation
	}
	p, _, err := o.pose(ctx)
	if err != nil {
		return nil, err
	}
	return &spatialmath.OrientationVector{OZ: 1, Theta: p.Theta}, nil
}

// CompassHeading is the GPS's heading, clockwise from north in degrees. Wheeled
// odometry gives none, as viam-server's does not unless told to.
func (o *Odometry) CompassHeading(ctx context.Context, extra map[string]interface{}) (float64, error) {
	if o.gps == nil {
		return 0, movementsensor.ErrMethodUnimplementedCompassHeading
	}
	p, _, err := o.pose(ctx)
	if err != nil {
		return 0, err
	}
	heading := math.Mod(o.gps.HeadingDeg-p.Theta*180/math.Pi, 360)
	if heading < 0 {
		heading += 360
	}
	return heading, nil
}

// LinearVelocity is how fast it drives forwards, along y, in metres a second.
func (o *Odometry) LinearVelocity(ctx context.Context, extra map[string]interface{}) (r3.Vector, error) {
	_, t, err := o.pose(ctx)
	if err != nil {
		return r3.Vector{}, err
	}
	return r3.Vector{Y: t.Linear / 1000}, nil
}

// AngularVelocity is how fast it turns, in degrees a second about z. A GPS gives none.
func (o *Odometry) AngularVelocity(ctx context.Context, extra map[string]interface{}) (spatialmath.AngularVelocity, error) {
	if o.gps != nil {
		return spatialmath.AngularVelocity{}, movementsensor.ErrMethodUnimplementedAngularVelocity
	}
	_, t, err := o.pose(ctx)
	if err != nil {
		return spatialmath.AngularVelocity{}, err
	}
	return spatialmath.AngularVelocity{Z: t.Angular}, nil
}

// LinearAcceleration is not given.
func (o *Odometry) LinearAcceleration(ctx context.Context, extra map[string]interface{}) (r3.Vector, error) {
	return r3.Vector{}, movementsensor.ErrMethodUnimplementedLinearAcceleration
}

// Readings are viam-server's usual readings of a movement sensor, and, as wheeled
// odometry, `position_meters_X` and `position_meters_Y`, as viam-server's adds.
func (o *Odometry) Readings(ctx context.Context, extra map[string]interface{}) (map[string]interface{}, error) {
	readings, err := movementsensor.DefaultAPIReadings(ctx, o, extra)
	if err != nil {
		return nil, err
	}
	if o.gps == nil {
		p, _, err := o.pose(ctx)
		if err != nil {
			return nil, err
		}
		readings["position_meters_X"] = p.X / 1000
		readings["position_meters_Y"] = p.Y / 1000
	}
	return readings, nil
}

// Properties says what it gives.
func (o *Odometry) Properties(ctx context.Context, extra map[string]interface{}) (*movementsensor.Properties, error) {
	if o.gps != nil {
		return &movementsensor.Properties{
			PositionSupported:       true,
			CompassHeadingSupported: true,
			LinearVelocitySupported: true,
		}, nil
	}
	return &movementsensor.Properties{
		PositionSupported:        true,
		OrientationSupported:     true,
		LinearVelocitySupported:  true,
		AngularVelocitySupported: true,
	}, nil
}

// Accuracy is not given.
func (o *Odometry) Accuracy(ctx context.Context, extra map[string]interface{}) (*movementsensor.Accuracy, error) {
	return movementsensor.UnimplementedOptionalAccuracies(), nil
}

// DoCommand knows nothing.
func (o *Odometry) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	return nil, errors.New("the simulated odometry takes no commands")
}
