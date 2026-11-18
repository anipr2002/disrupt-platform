// Package slowarm is an arm that takes time to move, for the motion-planning spike only.
//
// viam-server's fake arm jumps to every position at once, so nothing can be stopped
// part-way. This arm walks its joints toward each position at a fixed joint speed,
// on a goroutine of its own, the way an arm controller runs a trajectory it has been
// handed. What it does when the call that started a move is cancelled is chosen in its
// configuration, so the spike can see what viam-server does in each case:
//
//   - "stop": halt and return, as a well-behaved driver should;
//   - "return": return at once but keep moving, as a driver that has handed the
//     whole trajectory to a controller might;
//   - "ignore": keep moving and only return when the move ends.
//
// Every call that matters is kept as an event with its time, read back with DoCommand
// {"events": true}.
package slowarm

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
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// Model is disrupt-spike:arm:slow.
var Model = resource.NewModel("disrupt-spike", "arm", "slow")

// tick is how often the joints are moved on.
const tick = 5 * time.Millisecond

func init() {
	resource.RegisterComponent(arm.API, Model, resource.Registration[arm.Arm, *Config]{
		Constructor: New,
	})
}

// Config describes the arm.
type Config struct {
	ArmModel  string    `json:"arm-model"`
	SpeedRadS float64   `json:"speed_rad_s,omitempty"`
	OnCancel  string    `json:"on_cancel,omitempty"`
	Start     []float64 `json:"start,omitempty"`
}

// Validate checks the configuration.
func (c *Config) Validate(path string) ([]string, []string, error) {
	if c.ArmModel == "" {
		return nil, nil, errors.New("arm-model is needed, such as ur5e")
	}
	switch c.OnCancel {
	case "", "stop", "return", "ignore":
	default:
		return nil, nil, errors.New(`on_cancel is "stop", "return" or "ignore"`)
	}
	return nil, nil, nil
}

// Event is something that happened to the arm, at a Unix time in nanoseconds.
type Event struct {
	At   int64  `json:"at"`
	What string `json:"what"`
}

type motion struct {
	done chan struct{}
	err  error
}

// Arm is the slow arm.
type Arm struct {
	resource.Named
	resource.AlwaysRebuild
	logger   logging.Logger
	model    referenceframe.Model
	speed    float64
	onCancel string

	mu     sync.Mutex
	joints []float64
	queue  [][]float64
	cur    *motion
	events []Event
	// calls holds the positions each move was handed, exactly as received.
	calls [][][]float64

	quit chan struct{}
	wg   sync.WaitGroup
}

// New makes the arm and starts its controller.
func New(ctx context.Context, deps resource.Dependencies, conf resource.Config, logger logging.Logger) (arm.Arm, error) {
	cfg, err := resource.NativeConfig[*Config](conf)
	if err != nil {
		return nil, err
	}
	model, err := kinematics.ModelFromName(cfg.ArmModel, conf.Name)
	if err != nil {
		return nil, err
	}
	joints := make([]float64, len(model.DoF()))
	copy(joints, cfg.Start)
	a := &Arm{
		Named:    conf.ResourceName().AsNamed(),
		logger:   logger,
		model:    model,
		speed:    cfg.SpeedRadS,
		onCancel: cfg.OnCancel,
		joints:   joints,
		quit:     make(chan struct{}),
	}
	if a.speed <= 0 {
		a.speed = 0.5
	}
	if a.onCancel == "" {
		a.onCancel = "stop"
	}
	a.wg.Add(1)
	go a.run()
	return a, nil
}

func (a *Arm) note(what string) {
	a.events = append(a.events, Event{At: time.Now().UnixNano(), What: what})
	a.logger.Infof("slow arm: %s", what)
}

// run is the controller: it walks the joints toward the head of the queue in joint
// space, all joints arriving together, at the configured speed.
func (a *Arm) run() {
	defer a.wg.Done()
	t := time.NewTicker(tick)
	defer t.Stop()
	step := a.speed * tick.Seconds()
	for {
		select {
		case <-a.quit:
			return
		case <-t.C:
		}
		a.mu.Lock()
		if len(a.queue) > 0 {
			goal := a.queue[0]
			far := 0.0
			for i := range a.joints {
				far = math.Max(far, math.Abs(goal[i]-a.joints[i]))
			}
			if far <= step {
				copy(a.joints, goal)
				a.queue = a.queue[1:]
			} else {
				f := step / far
				for i := range a.joints {
					a.joints[i] += (goal[i] - a.joints[i]) * f
				}
			}
			if len(a.queue) == 0 && a.cur != nil {
				a.note("move finished")
				close(a.cur.done)
				a.cur = nil
			}
		}
		a.mu.Unlock()
	}
}

// halt empties the queue and ends the current move with err. Holds a.mu.
func (a *Arm) halt(err error) {
	a.queue = nil
	if a.cur != nil {
		a.cur.err = err
		close(a.cur.done)
		a.cur = nil
	}
}

func (a *Arm) start(ctx context.Context, steps [][]float64) error {
	for _, s := range steps {
		if len(s) != len(a.joints) {
			return errors.New("wrong number of joints")
		}
	}
	a.mu.Lock()
	if a.cur != nil {
		a.note("move superseded")
		a.halt(errors.New("superseded by another move"))
	}
	m := &motion{done: make(chan struct{})}
	a.cur = m
	a.queue = nil
	for _, s := range steps {
		a.queue = append(a.queue, append([]float64(nil), s...))
	}
	a.calls = append(a.calls, a.queue)
	a.note(fmt.Sprintf("move started through %d positions", len(steps)))
	a.mu.Unlock()

	select {
	case <-m.done:
		return m.err
	case <-ctx.Done():
	}
	a.mu.Lock()
	a.note("call cancelled while moving (" + a.onCancel + ")")
	switch a.onCancel {
	case "stop":
		if a.cur == m {
			a.halt(ctx.Err())
		}
		a.mu.Unlock()
		return ctx.Err()
	case "return":
		a.mu.Unlock()
		return ctx.Err()
	default:
		a.mu.Unlock()
		<-m.done
		return m.err
	}
}

// MoveThroughJointPositions moves through the positions in order.
func (a *Arm) MoveThroughJointPositions(
	ctx context.Context, positions [][]referenceframe.Input, _ *arm.MoveOptions, _ map[string]any,
) error {
	return a.start(ctx, positions)
}

// MoveToJointPositions moves to one position.
func (a *Arm) MoveToJointPositions(ctx context.Context, joints []referenceframe.Input, _ map[string]interface{}) error {
	return a.start(ctx, [][]float64{joints})
}

// GoToInputs moves through the steps in order.
func (a *Arm) GoToInputs(ctx context.Context, steps ...[]referenceframe.Input) error {
	return a.start(ctx, steps)
}

// MoveThroughJointPositionsStreamed is not offered.
func (a *Arm) MoveThroughJointPositionsStreamed(
	context.Context, <-chan []arm.TrajectoryPoint, chan<- arm.Response, map[string]interface{},
) error {
	return errors.ErrUnsupported
}

// MoveToPosition is not offered: the spike moves this arm through the motion service.
func (a *Arm) MoveToPosition(context.Context, spatialmath.Pose, map[string]interface{}) error {
	return errors.ErrUnsupported
}

// Stop halts the arm where it is.
func (a *Arm) Stop(ctx context.Context, _ map[string]interface{}) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.note("stop called")
	a.halt(errors.New("stopped"))
	return nil
}

// IsMoving says whether a move is under way.
func (a *Arm) IsMoving(context.Context) (bool, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	return len(a.queue) > 0, nil
}

// JointPositions returns the joints now.
func (a *Arm) JointPositions(context.Context, map[string]interface{}) ([]referenceframe.Input, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	return append([]float64(nil), a.joints...), nil
}

// CurrentInputs returns the joints now.
func (a *Arm) CurrentInputs(ctx context.Context) ([]referenceframe.Input, error) {
	return a.JointPositions(ctx, nil)
}

// Kinematics returns the arm's kinematic model.
func (a *Arm) Kinematics(context.Context) (referenceframe.Model, error) {
	return a.model, nil
}

// EndPosition returns the pose of the arm's end.
func (a *Arm) EndPosition(ctx context.Context, _ map[string]interface{}) (spatialmath.Pose, error) {
	j, _ := a.JointPositions(ctx, nil)
	return a.model.Transform(j)
}

// Geometries returns the arm's geometries where it is now.
func (a *Arm) Geometries(ctx context.Context, _ map[string]interface{}) ([]spatialmath.Geometry, error) {
	j, _ := a.JointPositions(ctx, nil)
	g, err := a.model.Geometries(j)
	if err != nil {
		return nil, err
	}
	return g.Geometries(), nil
}

// Get3DModels returns no meshes.
func (a *Arm) Get3DModels(context.Context, map[string]interface{}) (map[string]*commonpb.Mesh, error) {
	return map[string]*commonpb.Mesh{}, nil
}

// Properties says what the arm supports.
func (a *Arm) Properties(context.Context, map[string]interface{}) (arm.Properties, error) {
	return arm.Properties{}, nil
}

// SetManualMode is not offered.
func (a *Arm) SetManualMode(context.Context, bool, time.Duration, map[string]interface{}) error {
	return errors.ErrUnsupported
}

// ManualMode is not offered.
func (a *Arm) ManualMode(context.Context, map[string]interface{}) (bool, error) {
	return false, errors.ErrUnsupported
}

// DoCommand {"events": true} returns what has happened to the arm; {"clear": true}
// forgets it and the calls; {"calls": true} returns the positions each move was
// handed; {"set": [joints]} puts the arm there at once, ending any move.
func (a *Arm) DoCommand(_ context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	out := map[string]interface{}{}
	if _, ok := cmd["events"]; ok {
		list := make([]interface{}, len(a.events))
		for i, e := range a.events {
			list[i] = map[string]interface{}{"at": float64(e.At), "what": e.What}
		}
		out["events"] = list
	}
	if _, ok := cmd["calls"]; ok {
		list := make([]interface{}, len(a.calls))
		for i, c := range a.calls {
			steps := make([]interface{}, len(c))
			for j, s := range c {
				joints := make([]interface{}, len(s))
				for k, v := range s {
					joints[k] = v
				}
				steps[j] = joints
			}
			list[i] = steps
		}
		out["calls"] = list
	}
	if _, ok := cmd["clear"]; ok {
		a.events = nil
		a.calls = nil
	}
	if set, ok := cmd["set"].([]interface{}); ok {
		if len(set) != len(a.joints) {
			return nil, errors.New("wrong number of joints")
		}
		a.halt(errors.New("reset"))
		for i, v := range set {
			f, ok := v.(float64)
			if !ok {
				return nil, errors.New("joints are numbers")
			}
			a.joints[i] = f
		}
	}
	return out, nil
}

// Close stops the controller.
func (a *Arm) Close(context.Context) error {
	close(a.quit)
	a.wg.Wait()
	return nil
}
