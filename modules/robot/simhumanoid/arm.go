package simhumanoid

import (
	"context"
	"errors"
	"fmt"
	"math"
	"sync"
	"time"

	commonpb "go.viam.com/api/common/v1"

	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/grpc"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// ArmModel is disrupt:sim:humanoid-arm.
var ArmModel = resource.NewModel("disrupt", "sim", "humanoid-arm")

// How the joints follow their setpoints when the configuration does not say: as fast as
// a G1 arm's motors pull a joint at the driver's gains, about.
const (
	DefaultFollowSpeed = 360.0 // degrees a second
	DefaultLag         = 50 * time.Millisecond
)

// The driver's own timings: how long MoveThroughJointPositions holds each waypoint, and
// how long the arm says it is moving after a command.
const (
	waypointHold = 100 * time.Millisecond
	movingFor    = 500 * time.Millisecond
)

// How finely the joints' motion is worked out, and how often, and for how long, where
// they were is kept to measure their speed by.
const (
	step       = time.Millisecond
	sampleEach = 2 * time.Millisecond
	keepFor    = 60 * time.Second
)

func init() {
	resource.RegisterComponent(arm.API, ArmModel, resource.Registration[arm.Arm, *ArmConfig]{
		Constructor: NewArm,
	})
}

// ArmConfig describes one arm.
type ArmConfig struct {
	// Side is "left" or "right".
	Side string `json:"side"`
	// FollowDegsPerSec is the fastest a joint goes towards its setpoint, in degrees a
	// second.
	FollowDegsPerSec float64 `json:"follow_degs_per_sec,omitempty"`
	// LagMs is how long a joint takes to cover 63 % of a small step of its setpoint.
	LagMs float64 `json:"lag_ms,omitempty"`
}

// Validate checks the configuration.
func (c *ArmConfig) Validate(path string) ([]string, []string, error) {
	if c.Side != "left" && c.Side != "right" {
		return nil, nil, fmt.Errorf(`side must be "left" or "right", not %q`, c.Side)
	}
	if c.FollowDegsPerSec < 0 || c.LagMs < 0 {
		return nil, nil, errors.New("follow_degs_per_sec and lag_ms cannot be less than 0")
	}
	return nil, nil, nil
}

// sample is where the joints were at a time, in radians.
type sample struct {
	t      time.Time
	joints []float64
}

// Arm is a simulated G1 arm.
type Arm struct {
	resource.Named
	resource.AlwaysRebuild

	model  referenceframe.Model
	follow float64 // radians a second
	lag    float64 // seconds
	now    func() time.Time

	mu       sync.Mutex
	joints   []float64 // where they are, radians
	setpoint []float64
	at       time.Time // when joints was worked out for
	movingTo time.Time // the moving flag is up until then
	history  []sample  // oldest first
	sinceAt  time.Time // when the last sample was kept
}

// NewArm builds an arm at rest at zero.
func NewArm(
	ctx context.Context,
	deps resource.Dependencies,
	conf resource.Config,
	logger logging.Logger,
) (arm.Arm, error) {
	c, err := resource.NativeConfig[*ArmConfig](conf)
	if err != nil {
		return nil, err
	}
	model, err := ArmKinematics(c.Side, conf.Name)
	if err != nil {
		return nil, err
	}
	return newArm(conf.ResourceName().AsNamed(), model, *c, time.Now), nil
}

func newArm(named resource.Named, model referenceframe.Model, c ArmConfig, now func() time.Time) *Arm {
	follow, lag := c.FollowDegsPerSec, time.Duration(c.LagMs*float64(time.Millisecond))
	if follow == 0 {
		follow = DefaultFollowSpeed
	}
	if lag == 0 {
		lag = DefaultLag
	}
	dof := len(model.DoF())
	start := now()
	return &Arm{
		Named:    named,
		model:    model,
		follow:   follow * math.Pi / 180,
		lag:      lag.Seconds(),
		now:      now,
		joints:   make([]float64, dof),
		setpoint: make([]float64, dof),
		at:       start,
		sinceAt:  start,
		history:  []sample{{t: start, joints: make([]float64, dof)}},
	}
}

// advance works the joints out up to now: each goes towards its setpoint at its
// distance over the lag, never faster than the follow speed. Called with the lock held.
func (a *Arm) advance() {
	now := a.now()
	if !now.After(a.at) {
		return
	}
	if a.settled() {
		// Nothing moves, so nothing needs working out step by step.
		a.at = now
		if now.Sub(a.sinceAt) >= sampleEach {
			a.keep(now)
		}
		return
	}
	dt := step.Seconds()
	for a.at.Add(step).Before(now) || a.at.Add(step).Equal(now) {
		for j := range a.joints {
			v := (a.setpoint[j] - a.joints[j]) / a.lag
			v = math.Max(-a.follow, math.Min(a.follow, v))
			a.joints[j] += v * dt
		}
		a.at = a.at.Add(step)
		if a.at.Sub(a.sinceAt) >= sampleEach {
			a.keep(a.at)
		}
		if a.settled() {
			a.at = now
			break
		}
	}
}

// settled says whether every joint is at its setpoint, near enough to stop working it
// out.
func (a *Arm) settled() bool {
	for j := range a.joints {
		if math.Abs(a.setpoint[j]-a.joints[j]) > 1e-9 {
			return false
		}
	}
	return true
}

// keep notes where the joints are at t, forgetting what is older than keepFor.
func (a *Arm) keep(t time.Time) {
	a.history = append(a.history, sample{t: t, joints: append([]float64(nil), a.joints...)})
	a.sinceAt = t
	cut := 0
	for cut < len(a.history)-1 && t.Sub(a.history[cut].t) > keepFor {
		cut++
	}
	a.history = a.history[cut:]
}

// command makes `joints` the setpoint at once, as the driver writes it to the motors.
func (a *Arm) command(ctx context.Context, joints []referenceframe.Input) error {
	if len(joints) != len(a.joints) {
		return fmt.Errorf("expected %d joint positions, got %d", len(a.joints), len(joints))
	}
	if err := arm.CheckDesiredJointPositions(ctx, a, joints); err != nil {
		return err
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	a.advance()
	copy(a.setpoint, joints)
	a.movingTo = a.now().Add(movingFor)
	return nil
}

// JointPositions is where the joints are now, in radians.
func (a *Arm) JointPositions(ctx context.Context, extra map[string]interface{}) ([]referenceframe.Input, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.advance()
	return append([]float64(nil), a.joints...), nil
}

// CurrentInputs is where the joints are now.
func (a *Arm) CurrentInputs(ctx context.Context) ([]referenceframe.Input, error) {
	return a.JointPositions(ctx, nil)
}

// EndPosition is where the palm is now.
func (a *Arm) EndPosition(ctx context.Context, extra map[string]interface{}) (spatialmath.Pose, error) {
	joints, err := a.JointPositions(ctx, nil)
	if err != nil {
		return nil, err
	}
	return a.model.Transform(joints)
}

// MoveToPosition is refused, as the driver refuses it.
func (a *Arm) MoveToPosition(ctx context.Context, pose spatialmath.Pose, extra map[string]interface{}) error {
	return errors.New("MoveToPosition not supported")
}

// MoveToJointPositions sets the joints' setpoint and answers at once, before they get
// there.
func (a *Arm) MoveToJointPositions(ctx context.Context, joints []referenceframe.Input, extra map[string]interface{}) error {
	return a.command(ctx, joints)
}

// MoveThroughJointPositions sets each waypoint in turn, holding each 100 ms, and
// ignores `options`, as the driver does. A cancelled call stops setting waypoints, but
// the joints go on to the last one set.
func (a *Arm) MoveThroughJointPositions(
	ctx context.Context,
	positions [][]referenceframe.Input,
	_ *arm.MoveOptions,
	extra map[string]interface{},
) error {
	for _, waypoint := range positions {
		if err := a.command(ctx, waypoint); err != nil {
			return err
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(waypointHold):
		}
	}
	return nil
}

// MoveThroughJointPositionsStreamed sets each point in turn, with no times.
func (a *Arm) MoveThroughJointPositionsStreamed(
	ctx context.Context,
	batches <-chan []arm.TrajectoryPoint,
	responses chan<- arm.Response,
	extra map[string]interface{},
) error {
	for batch := range batches {
		for _, p := range batch {
			if err := a.command(ctx, p.Positions); err != nil {
				return err
			}
		}
		select {
		case responses <- arm.Response{}:
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	return nil
}

// GoToInputs goes through `steps` as MoveThroughJointPositions does.
func (a *Arm) GoToInputs(ctx context.Context, steps ...[]referenceframe.Input) error {
	return a.MoveThroughJointPositions(ctx, steps, nil, nil)
}

// Stop only lowers the moving flag: the joints go on to their setpoint, as the
// driver's do. Then it tells whatever asked with OnArmStop.
func (a *Arm) Stop(ctx context.Context, extra map[string]interface{}) error {
	a.mu.Lock()
	a.movingTo = time.Time{}
	a.mu.Unlock()
	armStopped()
	return nil
}

// IsMoving says yes for 500 ms after each command, whatever the joints do, as the
// driver does.
func (a *Arm) IsMoving(ctx context.Context) (bool, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.now().Before(a.movingTo), nil
}

// Kinematics is the arm's model.
func (a *Arm) Kinematics(ctx context.Context) (referenceframe.Model, error) {
	return a.model, nil
}

// Geometries are the arm's shapes where it is now.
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

// Fastest is how fast the arm's joints went, from what was kept: the fastest any joint
// covered ground over any span of `window` that began at or after `since`, in degrees a
// second, and which joint that was.
func (a *Arm) Fastest(since time.Time, window time.Duration) (float64, int) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.advance()
	fastest, joint := 0.0, -1
	end := 0
	for start := range a.history {
		from := a.history[start]
		if from.t.Before(since) {
			continue
		}
		if end < start {
			end = start
		}
		for end < len(a.history)-1 && a.history[end].t.Sub(from.t) < window {
			end++
		}
		to := a.history[end]
		span := to.t.Sub(from.t).Seconds()
		if span < window.Seconds()*0.999 {
			break
		}
		for j := range from.joints {
			speed := math.Abs(to.joints[j]-from.joints[j]) / span * 180 / math.Pi
			if speed > fastest {
				fastest, joint = speed, j
			}
		}
	}
	return fastest, joint
}

// DoCommand answers what the arm's own API cannot say:
//
//   - {"fastest": {"since_unix_ms": <ms>, "window_ms": <ms>}}: the fastest any joint
//     went over a span of window_ms (100 if not given) since that time (since the
//     oldest kept, 60 s, if not given), as {"degs_per_sec": …, "joint": …}, the joint
//     -1 when nothing was kept for long enough.
//   - {"setpoint": true}: the joints' setpoint, in degrees.
func (a *Arm) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	if raw, ok := cmd["fastest"]; ok {
		args, _ := raw.(map[string]interface{})
		since := time.Time{}
		if ms, ok := args["since_unix_ms"].(float64); ok {
			since = time.UnixMilli(int64(ms))
		}
		window := 100 * time.Millisecond
		if ms, ok := args["window_ms"].(float64); ok && ms > 0 {
			window = time.Duration(ms * float64(time.Millisecond))
		}
		speed, joint := a.Fastest(since, window)
		return map[string]interface{}{"degs_per_sec": speed, "joint": joint}, nil
	}
	if _, ok := cmd["setpoint"]; ok {
		a.mu.Lock()
		defer a.mu.Unlock()
		degrees := make([]interface{}, len(a.setpoint))
		for j, v := range a.setpoint {
			degrees[j] = v * 180 / math.Pi
		}
		return map[string]interface{}{"setpoint": degrees}, nil
	}
	return nil, errors.New(`the commands are {"fastest": {...}} and {"setpoint": true}`)
}

// Close does nothing: nothing runs in the background.
func (a *Arm) Close(ctx context.Context) error {
	return nil
}
