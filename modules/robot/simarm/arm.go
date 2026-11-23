// Package simarm is a simulated arm that moves no faster than it is asked to: model
// disrupt:sim:arm.
//
// viam-server 1.16.0's own arms with no hardware, rdk:builtin:fake and
// rdk:builtin:simulated, ignore the MoveOptions sent with MoveThroughJointPositions:
// the fake one reaches every waypoint at once, and the simulated one moves at the speed
// its configuration gives, whatever a run asks. A real arm's driver is meant to take
// max_vel_degs_per_sec and max_acc_degs_per_sec2 as ceilings. This one does, under its
// own speed and acceleration, so that the limit Disrupt sends with every run can be
// checked end to end, and a limited run timed.
//
// Between waypoints every joint goes straight, all arriving together, the joint that
// goes furthest speeding up at the acceleration allowed to the speed allowed and slowing
// down to rest at the waypoint (see Profile). Its position is worked out from the clock
// whenever it is read. Stop holds it where it is at once: it has no mass to slow down.
package simarm

import (
	"context"
	"errors"
	"fmt"
	"math"
	"sync"
	"time"

	commonpb "go.viam.com/api/common/v1"

	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/components/arm/kinematics"
	"go.viam.com/rdk/grpc"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// Model is disrupt:sim:arm.
var Model = resource.NewModel("disrupt", "sim", "arm")

// The speed and acceleration an arm is configured with when its configuration gives
// none: a brisk arm, so a limit sent with a run is what slows it.
const (
	DefaultSpeed        = 60.0
	DefaultAcceleration = 120.0
)

// How often a move waiting to end looks at the clock.
const poll = time.Millisecond

func init() {
	resource.RegisterComponent(arm.API, Model, resource.Registration[arm.Arm, *Config]{
		Constructor: New,
	})
}

// Config describes the arm.
type Config struct {
	// ArmModel names one of viam-server's own kinematic models, such as ur5e.
	ArmModel string `json:"arm-model"`
	// SpeedDegsPerSec is the fastest any joint goes, in degrees a second, when a run
	// asks for no slower.
	SpeedDegsPerSec float64 `json:"speed_degs_per_sec,omitempty"`
	// AccelerationDegsPerSec2 is how fast a joint speeds up and slows down, in degrees
	// a second squared, when a run asks for no gentler.
	AccelerationDegsPerSec2 float64 `json:"acceleration_degs_per_sec2,omitempty"`
}

// Validate checks the configuration.
func (c *Config) Validate(path string) ([]string, []string, error) {
	switch {
	case c.ArmModel == "":
		return nil, nil, errors.New("arm-model is needed: one of viam-server's own, such as ur5e")
	case c.SpeedDegsPerSec < 0:
		return nil, nil, errors.New("speed_degs_per_sec cannot be less than 0")
	case c.AccelerationDegsPerSec2 < 0:
		return nil, nil, errors.New("acceleration_degs_per_sec2 cannot be less than 0")
	}
	if _, err := kinematics.ModelFromName(c.ArmModel, ""); err != nil {
		return nil, nil, err
	}
	return nil, nil, nil
}

// Limits are what one move went at, and what it was asked to.
type Limits struct {
	// AskedSpeed and AskedAcceleration are the ceilings the move was sent with, in
	// degrees, or nil when none was.
	AskedSpeed        *float64
	AskedAcceleration *float64
	// Speed and Acceleration are what the arm went at: the lower of its own and what
	// was asked.
	Speed        float64
	Acceleration float64
	// Seconds is how long the whole move takes, if it is not stopped.
	Seconds float64
}

// Limited works out what a move goes at: the arm's own speed and acceleration, lowered
// to what `options` asks, if it asks. Per-joint ceilings count by their lowest, since
// every joint goes in step.
func Limited(speed, acceleration float64, options *arm.MoveOptions) Limits {
	limits := Limits{Speed: speed, Acceleration: acceleration}
	if options == nil {
		return limits
	}
	lowest := func(one float64, each []float64) *float64 {
		least := math.Inf(1)
		for _, v := range append([]float64{one}, each...) {
			if v > 0 {
				least = math.Min(least, v)
			}
		}
		if math.IsInf(least, 1) {
			return nil
		}
		deg := least * 180 / math.Pi
		return &deg
	}
	limits.AskedSpeed = lowest(options.MaxVelRads, options.MaxVelRadsJoints)
	limits.AskedAcceleration = lowest(options.MaxAccRads, options.MaxAccRadsJoints)
	if limits.AskedSpeed != nil {
		limits.Speed = math.Min(limits.Speed, *limits.AskedSpeed)
	}
	if limits.AskedAcceleration != nil {
		limits.Acceleration = math.Min(limits.Acceleration, *limits.AskedAcceleration)
	}
	return limits
}

// stretch is one straight move between two waypoints, in radians.
type stretch struct {
	from, to []float64
	profile  Profile
}

// move is one call's way through its waypoints, begun at start.
type move struct {
	start     time.Time
	stretches []stretch
	done      bool
	stopped   bool
}

// at is where the joints are `t` seconds into the move, and whether it is over.
func (m *move) at(t float64) ([]float64, bool) {
	for _, s := range m.stretches {
		d := s.profile.Duration()
		if t < d {
			f := s.profile.Fraction(t)
			joints := make([]float64, len(s.from))
			for j := range joints {
				joints[j] = s.from[j] + (s.to[j]-s.from[j])*f
			}
			return joints, false
		}
		t -= d
	}
	last := m.stretches[len(m.stretches)-1].to
	return append([]float64(nil), last...), true
}

// Plan lays out a move from `from` through `waypoints`, in radians, at `limits`.
func Plan(from []float64, waypoints [][]float64, limits Limits) []stretch {
	stretches := make([]stretch, 0, len(waypoints))
	here := from
	for _, to := range waypoints {
		furthest := 0.0
		for j := range to {
			furthest = math.Max(furthest, math.Abs(to[j]-here[j])*180/math.Pi)
		}
		stretches = append(stretches, stretch{
			from: here,
			to:   to,
			profile: Profile{
				Distance:     furthest,
				Speed:        limits.Speed,
				Acceleration: limits.Acceleration,
			},
		})
		here = to
	}
	return stretches
}

// Arm is a simulated arm that moves at what it is asked to.
type Arm struct {
	resource.Named
	resource.AlwaysRebuild

	model        referenceframe.Model
	speed        float64
	acceleration float64
	logger       logging.Logger
	now          func() time.Time

	mu sync.Mutex
	// joints is where it stood when its last move ended, in radians.
	joints  []float64
	current *move
	last    *Limits
}

// New builds the arm, standing at zero.
func New(
	ctx context.Context,
	deps resource.Dependencies,
	conf resource.Config,
	logger logging.Logger,
) (arm.Arm, error) {
	c, err := resource.NativeConfig[*Config](conf)
	if err != nil {
		return nil, err
	}
	model, err := kinematics.ModelFromName(c.ArmModel, conf.Name)
	if err != nil {
		return nil, err
	}
	speed, acceleration := c.SpeedDegsPerSec, c.AccelerationDegsPerSec2
	if speed == 0 {
		speed = DefaultSpeed
	}
	if acceleration == 0 {
		acceleration = DefaultAcceleration
	}
	return newArm(conf.ResourceName().AsNamed(), model, speed, acceleration, logger, time.Now), nil
}

func newArm(
	named resource.Named,
	model referenceframe.Model,
	speed, acceleration float64,
	logger logging.Logger,
	now func() time.Time,
) *Arm {
	return &Arm{
		Named:        named,
		model:        model,
		speed:        speed,
		acceleration: acceleration,
		logger:       logger,
		now:          now,
		joints:       make([]float64, len(model.DoF())),
	}
}

// settle brings the arm's joints up to now, ending a move that has finished. Called
// with the lock held.
func (a *Arm) settle() []float64 {
	if a.current == nil {
		return append([]float64(nil), a.joints...)
	}
	joints, done := a.current.at(a.now().Sub(a.current.start).Seconds())
	if done {
		a.joints = joints
		a.current.done = true
		a.current = nil
	}
	return joints
}

// halt holds the arm where it is now, ending the move under way. Called with the lock
// held.
func (a *Arm) halt() {
	if a.current == nil {
		return
	}
	a.joints = a.settle()
	if a.current != nil {
		a.current.stopped = true
		a.current = nil
	}
}

// JointPositions is where the joints are now, in radians.
func (a *Arm) JointPositions(ctx context.Context, extra map[string]interface{}) ([]referenceframe.Input, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.settle(), nil
}

// CurrentInputs is where the joints are now.
func (a *Arm) CurrentInputs(ctx context.Context) ([]referenceframe.Input, error) {
	return a.JointPositions(ctx, nil)
}

// EndPosition is where the arm's end is now.
func (a *Arm) EndPosition(ctx context.Context, extra map[string]interface{}) (spatialmath.Pose, error) {
	joints, err := a.JointPositions(ctx, nil)
	if err != nil {
		return nil, err
	}
	return a.model.Transform(joints)
}

// MoveToPosition is not simulated: viam-server's planner needs a C library this module
// is built without. Plan with the motion service, which uses the arm's kinematics, and
// run the joints.
func (a *Arm) MoveToPosition(ctx context.Context, pose spatialmath.Pose, extra map[string]interface{}) error {
	return grpc.UnimplementedError
}

// MoveToJointPositions goes straight to `joints`, at the arm's own speed.
func (a *Arm) MoveToJointPositions(ctx context.Context, joints []referenceframe.Input, extra map[string]interface{}) error {
	return a.MoveThroughJointPositions(ctx, [][]referenceframe.Input{joints}, nil, nil)
}

// GoToInputs goes through `steps`, at the arm's own speed.
func (a *Arm) GoToInputs(ctx context.Context, steps ...[]referenceframe.Input) error {
	return a.MoveThroughJointPositions(ctx, steps, nil, nil)
}

// MoveThroughJointPositions goes through `positions` in turn, no faster than `options`
// asks, and returns once there, or with an error once stopped. A move under way is
// ended where it stands first.
func (a *Arm) MoveThroughJointPositions(
	ctx context.Context,
	positions [][]referenceframe.Input,
	options *arm.MoveOptions,
	extra map[string]interface{},
) error {
	if len(positions) == 0 {
		return nil
	}
	dof := len(a.model.DoF())
	for _, p := range positions {
		if len(p) != dof {
			return fmt.Errorf("a waypoint of %d joints, for an arm of %d", len(p), dof)
		}
		if err := arm.CheckDesiredJointPositions(ctx, a, p); err != nil {
			return err
		}
	}
	limits := Limited(a.speed, a.acceleration, options)
	a.mu.Lock()
	a.halt()
	stretches := Plan(append([]float64(nil), a.joints...), positions, limits)
	for _, s := range stretches {
		limits.Seconds += s.profile.Duration()
	}
	a.last = &limits
	mine := &move{start: a.now(), stretches: stretches}
	a.current = mine
	a.mu.Unlock()

	for {
		a.mu.Lock()
		if a.current == mine {
			a.settle()
		}
		done, stopped := mine.done, mine.stopped
		if !done && !stopped && ctx.Err() != nil {
			a.halt()
			stopped = true
		}
		a.mu.Unlock()
		switch {
		case done:
			return nil
		case stopped && ctx.Err() != nil:
			return ctx.Err()
		case stopped:
			return errors.New("stopped before reaching the last waypoint")
		}
		time.Sleep(poll)
	}
}

// MoveThroughJointPositionsStreamed is not simulated.
func (a *Arm) MoveThroughJointPositionsStreamed(
	ctx context.Context,
	batches <-chan []arm.TrajectoryPoint,
	responses chan<- arm.Response,
	extra map[string]interface{},
) error {
	return grpc.UnimplementedError
}

// Stop holds the arm where it is, at once.
func (a *Arm) Stop(ctx context.Context, extra map[string]interface{}) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.halt()
	return nil
}

// IsMoving says whether a move is under way.
func (a *Arm) IsMoving(ctx context.Context) (bool, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.settle()
	return a.current != nil, nil
}

// Kinematics is the arm's kinematic model.
func (a *Arm) Kinematics(ctx context.Context) (referenceframe.Model, error) {
	return a.model, nil
}

// Geometries are the arm's links' shapes where they stand now.
func (a *Arm) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	joints, err := a.JointPositions(ctx, nil)
	if err != nil {
		return nil, err
	}
	shapes, err := a.model.Geometries(joints)
	if err != nil {
		return nil, err
	}
	return shapes.Geometries(), nil
}

// Get3DModels has none.
func (a *Arm) Get3DModels(ctx context.Context, extra map[string]interface{}) (map[string]*commonpb.Mesh, error) {
	return map[string]*commonpb.Mesh{}, nil
}

// Properties says the arm takes joints only.
func (a *Arm) Properties(ctx context.Context, extra map[string]interface{}) (arm.Properties, error) {
	return arm.Properties{}, nil
}

// SetManualMode is not simulated.
func (a *Arm) SetManualMode(ctx context.Context, manual bool, enabledFor time.Duration, extra map[string]interface{}) error {
	return grpc.UnimplementedError
}

// ManualMode is not simulated.
func (a *Arm) ManualMode(ctx context.Context, extra map[string]interface{}) (bool, error) {
	return false, grpc.UnimplementedError
}

// DoCommand answers {"last_move": true} with what the last move was asked to go at and
// went at, which the arm's own API cannot say: `asked_speed_degs_per_sec` and
// `asked_acceleration_degs_per_sec2`, null when the move asked for none;
// `speed_degs_per_sec` and `acceleration_degs_per_sec2`, what it went at; and `seconds`,
// how long it takes unstopped. Null before any move.
func (a *Arm) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	if _, ok := cmd["last_move"]; !ok {
		return nil, errors.New(`the only command is {"last_move": true}`)
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.last == nil {
		return map[string]interface{}{"last_move": nil}, nil
	}
	orNil := func(v *float64) interface{} {
		if v == nil {
			return nil
		}
		return *v
	}
	return map[string]interface{}{"last_move": map[string]interface{}{
		"asked_speed_degs_per_sec":         orNil(a.last.AskedSpeed),
		"asked_acceleration_degs_per_sec2": orNil(a.last.AskedAcceleration),
		"speed_degs_per_sec":               a.last.Speed,
		"acceleration_degs_per_sec2":       a.last.Acceleration,
		"seconds":                          a.last.Seconds,
	}}, nil
}

// Close ends a move under way.
func (a *Arm) Close(ctx context.Context) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.halt()
	return nil
}
