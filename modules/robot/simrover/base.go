package simrover

import (
	"context"
	"errors"
	"math"
	"sync"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/base"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// BaseModel is disrupt:sim:base.
var BaseModel = resource.NewModel("disrupt", "sim", "base")

// BaseConfig is how the base is built. Every field has a default.
type BaseConfig struct {
	// WidthMM is the distance between its wheels; 400 when not given.
	WidthMM float64 `json:"width_mm,omitempty"`
	// WheelCircumferenceMM is how far one turn of a wheel drives it; 300 when not given.
	WheelCircumferenceMM float64 `json:"wheel_circumference_mm,omitempty"`
	// MaxSpeedMMPerSec is how fast full power drives it forwards; 500 when not given.
	MaxSpeedMMPerSec float64 `json:"max_speed_mm_per_sec,omitempty"`
	// MaxDegsPerSec is how fast full power turns it; 90 when not given.
	MaxDegsPerSec float64 `json:"max_degs_per_sec,omitempty"`
}

// Validate refuses sizes and speeds below zero.
func (c *BaseConfig) Validate(path string) ([]string, []string, error) {
	if c.WidthMM < 0 || c.WheelCircumferenceMM < 0 || c.MaxSpeedMMPerSec < 0 || c.MaxDegsPerSec < 0 {
		return nil, nil, resource.NewConfigValidationError(path, errors.New("sizes and speeds cannot be below zero"))
	}
	return nil, nil, nil
}

func (c *BaseConfig) withDefaults() BaseConfig {
	out := *c
	if out.WidthMM == 0 {
		out.WidthMM = 400
	}
	if out.WheelCircumferenceMM == 0 {
		out.WheelCircumferenceMM = 300
	}
	if out.MaxSpeedMMPerSec == 0 {
		out.MaxSpeedMMPerSec = 500
	}
	if out.MaxDegsPerSec == 0 {
		out.MaxDegsPerSec = 90
	}
	return out
}

func init() {
	resource.RegisterComponent(base.API, BaseModel, resource.Registration[base.Base, *BaseConfig]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (base.Base, error) {
			c, err := resource.NativeConfig[*BaseConfig](conf)
			if err != nil {
				return nil, err
			}
			return NewBase(conf.ResourceName(), *c, time.Now), nil
		},
	})
}

// Base is the simulated base.
type Base struct {
	resource.Named
	resource.AlwaysRebuild
	config BaseConfig
	now    func() time.Time

	mu     sync.Mutex
	motion Motion
	// Closed and replaced whenever the base is told something new, which ends a move
	// waiting to finish.
	changed chan struct{}
}

// NewBase is a base standing where it started, reading the time from `now`.
func NewBase(name resource.Name, config BaseConfig, now func() time.Time) *Base {
	return &Base{
		Named:   name.AsNamed(),
		config:  config.withDefaults(),
		now:     now,
		motion:  NewMotion(Pose{}, now()),
		changed: make(chan struct{}),
	}
}

// Pose is where it is now.
func (b *Base) Pose() Pose {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.motion.At(b.now())
}

// drive sets it moving at `t`, ending any move under way, and gives a channel closed
// when it is next told something, and when it started.
func (b *Base) drive(t Twist) (<-chan struct{}, time.Time) {
	b.mu.Lock()
	defer b.mu.Unlock()
	now := b.now()
	b.motion = b.motion.Drive(t, now)
	close(b.changed)
	b.changed = make(chan struct{})
	return b.changed, now
}

// SetVelocity drives it at `linear.Y` millimetres a second forwards and `angular.Z`
// degrees a second anticlockwise until told otherwise.
func (b *Base) SetVelocity(ctx context.Context, linear, angular r3.Vector, extra map[string]interface{}) error {
	b.drive(Twist{Linear: linear.Y, Angular: angular.Z})
	return nil
}

// SetPower drives it at a share of its full speed, each from -1 to 1.
func (b *Base) SetPower(ctx context.Context, linear, angular r3.Vector, extra map[string]interface{}) error {
	b.drive(Twist{
		Linear:  clamp(linear.Y) * b.config.MaxSpeedMMPerSec,
		Angular: clamp(angular.Z) * b.config.MaxDegsPerSec,
	})
	return nil
}

func clamp(v float64) float64 {
	return math.Max(-1, math.Min(1, v))
}

// MoveStraight drives `distanceMm` forwards, or back if negative, at `mmPerSec`, and
// returns once there, or once told something else.
func (b *Base) MoveStraight(ctx context.Context, distanceMm int, mmPerSec float64, extra map[string]interface{}) error {
	speed := math.Abs(mmPerSec)
	if distanceMm == 0 || speed == 0 {
		return nil
	}
	if distanceMm < 0 {
		speed = -speed
	}
	return b.moveFor(ctx, Twist{Linear: speed}, math.Abs(float64(distanceMm))/math.Abs(speed))
}

// Spin turns `angleDeg` on the spot, anticlockwise if positive, at `degsPerSec`, and
// returns once turned, or once told something else.
func (b *Base) Spin(ctx context.Context, angleDeg, degsPerSec float64, extra map[string]interface{}) error {
	rate := math.Abs(degsPerSec)
	if angleDeg == 0 || rate == 0 {
		return nil
	}
	if angleDeg < 0 {
		rate = -rate
	}
	return b.moveFor(ctx, Twist{Angular: rate}, math.Abs(angleDeg)/math.Abs(rate))
}

func (b *Base) moveFor(ctx context.Context, t Twist, seconds float64) error {
	length := time.Duration(seconds * float64(time.Second))
	changed, started := b.drive(t)
	timer := time.NewTimer(length)
	defer timer.Stop()
	select {
	case <-timer.C:
		b.mu.Lock()
		defer b.mu.Unlock()
		select {
		case <-changed:
			// Told something else just as the move ended; that stands.
		default:
			// It stops exactly where the move ends, however late the timer.
			b.motion = b.motion.Drive(Twist{}, started.Add(length))
			close(b.changed)
			b.changed = make(chan struct{})
		}
		return nil
	case <-changed:
		return nil
	case <-ctx.Done():
		b.drive(Twist{})
		return ctx.Err()
	}
}

// Stop stands it still where it is.
func (b *Base) Stop(ctx context.Context, extra map[string]interface{}) error {
	b.drive(Twist{})
	return nil
}

// IsMoving says whether it is moving.
func (b *Base) IsMoving(ctx context.Context) (bool, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.motion.Twist().Moving(), nil
}

// Properties gives its width and wheels' circumference, as viam-server's own bases do.
func (b *Base) Properties(ctx context.Context, extra map[string]interface{}) (base.Properties, error) {
	return base.Properties{
		WidthMeters:              b.config.WidthMM / 1000,
		WheelCircumferenceMeters: b.config.WheelCircumferenceMM / 1000,
	}, nil
}

// Geometries gives none: its shape is its frame's, in the configuration.
func (b *Base) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	return nil, nil
}

// DoCommand answers {"pose": true} with where it truly is: `x_mm`, `y_mm` and
// `theta_deg`, anticlockwise from where it started, and how it is moving:
// `linear_mm_per_sec` and `angular_degs_per_sec`. That is what the simulated
// movement sensor reports, and what a test checks a drawn rover against.
func (b *Base) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	if want, _ := cmd["pose"].(bool); want {
		b.mu.Lock()
		p, t := b.motion.At(b.now()), b.motion.Twist()
		b.mu.Unlock()
		return map[string]interface{}{
			"x_mm":                 p.X,
			"y_mm":                 p.Y,
			"theta_deg":            p.Theta * 180 / math.Pi,
			"linear_mm_per_sec":    t.Linear,
			"angular_degs_per_sec": t.Angular,
		}, nil
	}
	return nil, errors.New(`the simulated base knows only {"pose": true}`)
}

// Close stops it.
func (b *Base) Close(ctx context.Context) error {
	return b.Stop(ctx, nil)
}
