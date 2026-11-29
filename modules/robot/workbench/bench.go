// Package workbench is a simulated factory workbench where a Unitree G1 sweeps its palms
// over a slab covered with balls, turning each green as it touches it: models
// disrupt:sim:workbench (the bench, a sensor that runs the task and says how it goes),
// disrupt:sim:workbench-world (a world state store of everything in the cell),
// disrupt:sim:workbench-camera (an overhead camera that draws the cell),
// disrupt:sim:lidar (a Livox MID-360 on the robot's head) and disrupt:sim:radar (a
// safety radar on the bench's front edge, watching the aisle).
//
// The bench owns the world: the slab and its balls, the panel against the back wall, the
// cart and pallet in the aisle and a person walking it. The other models find it by its
// name in this process (their "bench" attribute) and see the same world. The robot is
// simhumanoid's G1: the bench drives its two arms, reads its mode switch, and is told by
// simhumanoid when anything stops an arm, as Disrupt's Stop does through viam-server's
// StopAll, so the task pauses and stays paused until it is started again.
//
// Sizes are millimetres in the world frame, z up from the floor, the bench centred on the
// origin with its long side along x (world.go).
package workbench

import (
	"context"
	"errors"
	"fmt"
	"math"
	"math/rand/v2"
	"sync"
	"time"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/components/sensor"
	toggleswitch "go.viam.com/rdk/components/switch"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"

	"disrupt/robot/simhumanoid"
)

// Model is disrupt:sim:workbench.
var Model = resource.NewModel("disrupt", "sim", "workbench")

// defaultRollOff is the chance that a ball on the slab's edge rolls off when a palm first
// touches it in a pass: with a dozen edge balls in reach, one in about 25 passes.
const defaultRollOff = 0.003

// restFor is how long the robot waits with its palms lifted once everything it can reach
// is green, before the balls are turned red for the next slab.
const restFor = 3 * time.Second

// callTimeout bounds every call to another component, so the task never hangs on one.
const callTimeout = 400 * time.Millisecond

func init() {
	resource.RegisterComponent(sensor.API, Model, resource.Registration[sensor.Sensor, *Config]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (sensor.Sensor, error) {
			c, err := resource.NativeConfig[*Config](conf)
			if err != nil {
				return nil, err
			}
			return New(ctx, deps, conf.ResourceName(), *c, logger)
		},
	})
}

// Config is the bench's attributes.
type Config struct {
	// LeftArm, RightArm, Body and Mode name the G1's components: left-arm, right-arm,
	// body and mode unless given.
	LeftArm  string `json:"left_arm,omitempty"`
	RightArm string `json:"right_arm,omitempty"`
	Body     string `json:"body,omitempty"`
	Mode     string `json:"mode,omitempty"`
	// Robot is where the body's frame is in the world: the same as the body component's
	// frame in the configuration.
	Robot RobotPlace `json:"robot"`
	// RollOffChance is the chance a ball on the slab's edge rolls off the bench when a
	// palm first touches it in a pass; 0.003 unless given.
	RollOffChance *float64 `json:"roll_off_chance,omitempty"`
	// StartPaused leaves the task paused until {"start": true}.
	StartPaused bool `json:"start_paused,omitempty"`
	// Seed seeds the noise, so a run can be repeated.
	Seed uint64 `json:"seed,omitempty"`
}

func or(name, fallback string) string {
	if name == "" {
		return fallback
	}
	return name
}

func (c *Config) names() (leftArm, rightArm, body, mode string) {
	return or(c.LeftArm, "left-arm"), or(c.RightArm, "right-arm"), or(c.Body, "body"), or(c.Mode, "mode")
}

// Validate needs the robot's place, and depends on its arms, body and mode switch.
func (c *Config) Validate(path string) ([]string, []string, error) {
	if c.Robot.Z == 0 {
		return nil, nil, fmt.Errorf(`%s: give "robot": {"x", "y", "z", "yaw_deg"}, the body's frame in the world`, path)
	}
	if c.RollOffChance != nil && (*c.RollOffChance < 0 || *c.RollOffChance > 1) {
		return nil, nil, errors.New("roll_off_chance is from 0 to 1")
	}
	l, r, b, m := c.names()
	return []string{l, r, b, m}, nil, nil
}

// The task's phases.
const (
	approaching = iota // moving from wherever the arms are to over the first row
	sweeping           // a pass over the slab
	resting            // everything reachable is green; waiting before the next slab
)

// Bench is the workbench: the world, and the task the robot does in it.
type Bench struct {
	resource.Named
	resource.AlwaysRebuild
	logger logging.Logger

	arms    [2]arm.Arm
	mode    toggleswitch.Switch
	robot   *robot
	pass    *pass
	rollOff float64
	began   time.Time

	// command is held while joints are on their way to the arms, so a pause waits for
	// them to arrive and none follow it.
	command sync.Mutex

	mu        sync.Mutex
	w         world
	rng       *rand.Rand
	running   bool
	pausedBy  string
	robotDown bool
	modeName  string
	cycle     int
	joints    [2][]float64 // where the arms were last read to be
	palms     [2]r3.Vector
	force     [2]float64
	phase     int
	from      [2][]float64 // where an approach starts
	since     time.Time    // when the phase began
	takes     time.Duration
	touched   map[int]bool // edge balls a palm has touched this pass
	reach     map[int]bool // balls the palms pass over
	lastT     float64

	cancel     context.CancelFunc
	done       chan struct{}
	removeHook func()
}

// New builds the bench, plans the robot's passes over the slab and starts the task.
func New(ctx context.Context, deps resource.Dependencies, name resource.Name, conf Config, logger logging.Logger) (*Bench, error) {
	leftName, rightName, bodyName, modeName := conf.names()
	b := &Bench{Named: name.AsNamed(), logger: logger, rollOff: defaultRollOff, began: time.Now()}
	if conf.RollOffChance != nil {
		b.rollOff = *conf.RollOffChance
	}
	var err error
	for side, n := range []string{leftName, rightName} {
		if b.arms[side], err = arm.FromDependencies(deps, n); err != nil {
			return nil, err
		}
	}
	if b.mode, err = toggleswitch.FromDependencies(deps, modeName); err != nil {
		return nil, err
	}
	body, err := arm.FromDependencies(deps, bodyName)
	if err != nil {
		return nil, err
	}
	bodyJoints, err := body.JointPositions(ctx, nil)
	if err != nil {
		return nil, fmt.Errorf("reading where the body's joints stand: %w", err)
	}
	if b.robot, err = newRobot(conf.Robot, bodyJoints); err != nil {
		return nil, err
	}
	b.w = newWorld()
	centres := make([]r3.Vector, len(b.w.balls))
	for i := range b.w.balls {
		centres[i] = b.w.ballAt(i)
	}
	planned := time.Now()
	if b.pass, err = b.robot.planPass(centres); err != nil {
		return nil, err
	}
	logger.Infof("planned a pass of %d rows, %.1f s, over %d balls in %v; palms within %.1f mm of their targets, joints moving at most %.1f° a tick",
		b.pass.rows, float64(len(b.pass.joints))*tick, len(b.pass.reach), time.Since(planned).Round(time.Millisecond),
		b.pass.worst, b.pass.jump*180/math.Pi)
	b.reach = map[int]bool{}
	for _, i := range b.pass.reach {
		b.reach[i] = true
	}
	seed := conf.Seed
	if seed == 0 {
		seed = uint64(time.Now().UnixNano())
	}
	b.rng = rand.New(rand.NewPCG(seed, seed^0x9e3779b97f4a7c15))
	b.touched = map[int]bool{}
	for side := range b.arms {
		q, err := b.arms[side].JointPositions(ctx, nil)
		if err != nil {
			return nil, fmt.Errorf("reading where the %s arm is: %w", sideNames[side], err)
		}
		b.joints[side] = q
	}
	b.w.person.step(0, 0)
	if !conf.StartPaused {
		b.startLocked(time.Now())
	} else {
		b.pausedBy = "start_paused"
	}
	b.removeHook = simhumanoid.OnArmStop(func() { b.pause("stop") })
	loop, cancel := context.WithCancel(context.Background())
	b.cancel, b.done = cancel, make(chan struct{})
	go b.run(loop)
	register(name.ShortName(), b)
	return b, nil
}

// run steps the world fifty times a second: the person walks, the arms are read and
// commanded, and the mode switch is watched.
func (b *Bench) run(ctx context.Context) {
	defer close(b.done)
	ticker := time.NewTicker(20 * time.Millisecond)
	defer ticker.Stop()
	var lastCommand, lastRead, lastMode time.Time
	for {
		select {
		case <-ctx.Done():
			return
		case now := <-ticker.C:
			b.mu.Lock()
			t := now.Sub(b.began).Seconds()
			b.w.person.step(t, t-b.lastT)
			b.lastT = t
			b.mu.Unlock()
			if now.Sub(lastMode) >= 250*time.Millisecond {
				b.watchMode(ctx)
				lastMode = now
			}
			if now.Sub(lastRead) >= 40*time.Millisecond {
				b.readArms(ctx, t)
				lastRead = now
			}
			if now.Sub(lastCommand) >= time.Duration(tick*float64(time.Second)) {
				b.drive(ctx, now)
				lastCommand = now
			}
		}
	}
}

// watchMode reads the mode switch: at zero_torque or damp a G1 drops, so the task pauses.
func (b *Bench) watchMode(ctx context.Context) {
	call, cancel := context.WithTimeout(ctx, callTimeout)
	defer cancel()
	position, err := b.mode.GetPosition(call, nil)
	if err != nil {
		return
	}
	down := position < 2
	name := fmt.Sprint(position)
	if int(position) < len(simhumanoid.Modes) {
		name = simhumanoid.Modes[position]
	}
	b.mu.Lock()
	b.modeName = name
	fell := down && !b.robotDown
	b.robotDown = down
	b.mu.Unlock()
	if fell {
		b.logger.Warnf("the robot's mode is %s: it would drop, so the task pauses", name)
		b.pause("robot")
	}
}

// readArms reads where the arms are, and works out what the palms touch.
func (b *Bench) readArms(ctx context.Context, t float64) {
	var q [2][]float64
	for side := range b.arms {
		call, cancel := context.WithTimeout(ctx, callTimeout)
		joints, err := b.arms[side].JointPositions(call, nil)
		cancel()
		if err != nil {
			return
		}
		q[side] = joints
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	b.joints = q
	for side := range q {
		palm, ok := b.robot.palm(side, q[side])
		if !ok {
			continue
		}
		b.palms[side] = palm
		b.force[side] = b.touch(side, palm, t)
	}
}

// touch turns green every ball under a palm resting on the balls, perhaps rolling one off
// the edge, and answers the palm's contact force in newtons. Called with the lock held.
func (b *Bench) touch(side int, palm r3.Vector, t float64) float64 {
	noise := b.rng.NormFloat64() * 0.15
	if b.w.slabFallen || b.robotDown {
		// Nothing under the palms, or a robot on the floor touches nothing.
		return noise
	}
	tops := slabTop + 2*ballR
	if palm.Z-palmHalf > tops+press {
		return noise
	}
	// The balls are on a grid: only those around the palm can be under it.
	col := int(math.Round(palm.X/ballPitch + float64(columns-1)/2))
	row := int(math.Round(palm.Y/ballPitch + float64(rows-1)/2))
	contact := false
	for r := row - 1; r <= row+1; r++ {
		for c := col - 1; c <= col+1; c++ {
			if r < 0 || r >= rows || c < 0 || c >= columns {
				continue
			}
			i := r*columns + c
			ball := &b.w.balls[i]
			if ball.fallen {
				continue
			}
			centre := b.w.ballAt(i)
			if math.Hypot(palm.X-centre.X, palm.Y-centre.Y) >= 40 {
				continue
			}
			contact = true
			ball.green = true
			if ball.edge() && !b.touched[i] {
				b.touched[i] = true
				if b.rng.Float64() < b.rollOff {
					b.w.rollOff(i, b.rng)
					b.logger.Infof("ball-r%d-c%d rolled off the bench", ball.row, ball.col)
				}
			}
		}
	}
	if !contact {
		return noise
	}
	// Pressed a little into the balls, as the palm is aimed, it pushes about 20 N, more
	// the further it presses, with a slow wobble from the stroke.
	pressed := tops + palmHalf + press + 3 - palm.Z
	f := 11 + 1.0*pressed + 1.5*math.Sin(2*math.Pi*1.3*t+float64(side)) + b.rng.NormFloat64()*0.8
	return math.Max(0, math.Min(45, f))
}

// drive sends the arms where the task wants them next, unless it is paused.
func (b *Bench) drive(ctx context.Context, now time.Time) {
	b.command.Lock()
	defer b.command.Unlock()
	b.mu.Lock()
	if !b.running {
		b.mu.Unlock()
		return
	}
	target := b.nextLocked(now)
	b.mu.Unlock()
	if target[0] == nil {
		return
	}
	for side := range b.arms {
		call, cancel := context.WithTimeout(ctx, callTimeout)
		err := b.arms[side].MoveToJointPositions(call, target[side], nil)
		cancel()
		if err != nil && ctx.Err() == nil {
			b.logger.Debugf("commanding the %s arm: %v", sideNames[side], err)
		}
	}
}

// nextLocked moves the task on to `now` and answers the joints the arms should go to.
// Called with the lock held.
func (b *Bench) nextLocked(now time.Time) [2][]float64 {
	hover := b.pass.joints[0]
	switch b.phase {
	case approaching:
		s := 1.0
		if b.takes > 0 {
			s = math.Min(1, float64(now.Sub(b.since))/float64(b.takes))
		}
		s = s * s * (3 - 2*s)
		var out [2][]float64
		for side := range out {
			out[side] = make([]float64, len(hover[side]))
			for j := range out[side] {
				from := hover[side][j]
				if j < len(b.from[side]) {
					from = b.from[side][j]
				}
				out[side][j] = from + (hover[side][j]-from)*s
			}
		}
		if now.Sub(b.since) >= b.takes {
			b.phase, b.since = sweeping, now
		}
		return out
	case resting:
		if now.Sub(b.since) >= restFor {
			b.cycle++
			for i := range b.w.balls {
				b.w.balls[i].green = false
			}
			b.touched = map[int]bool{}
			b.phase, b.since = sweeping, now
		}
		return hover
	default:
		i := int(now.Sub(b.since).Seconds() / tick)
		if i < len(b.pass.joints) {
			return b.pass.joints[i]
		}
		// The pass is over: the next slab when everything reachable is green, otherwise
		// another pass.
		done := true
		for i := range b.reach {
			if ball := b.w.balls[i]; !ball.fallen && !ball.green {
				done = false
				break
			}
		}
		b.touched = map[int]bool{}
		if done {
			b.phase = resting
		}
		b.since = now
		return hover
	}
}

// startLocked starts the task: the arms go from where they are to over the first row,
// at no more than 60° a second, then sweep. Called with the lock held.
func (b *Bench) startLocked(now time.Time) {
	hover := b.pass.joints[0]
	furthest := 0.0
	for side := range hover {
		for j := range hover[side] {
			if j < len(b.joints[side]) {
				furthest = math.Max(furthest, math.Abs(hover[side][j]-b.joints[side][j]))
			}
		}
	}
	takes := time.Duration(furthest / (60 * math.Pi / 180) * float64(time.Second))
	b.takes = max(time.Second, min(4*time.Second, takes))
	b.from = [2][]float64{append([]float64(nil), b.joints[0]...), append([]float64(nil), b.joints[1]...)}
	b.phase, b.since = approaching, now
	b.touched = map[int]bool{}
	b.running, b.pausedBy = true, ""
}

// pause stops driving the arms, once any command on its way has arrived, until the task
// is started again. `why` says what paused it: stop, pause, slab or robot.
func (b *Bench) pause(why string) {
	b.command.Lock()
	defer b.command.Unlock()
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.running {
		b.logger.Infof("the task pauses: %s", why)
	}
	b.running = false
	if b.pausedBy == "" || why == "robot" || why == "slab" {
		b.pausedBy = why
	}
}

func flag(on bool) float64 {
	if on {
		return 1
	}
	return 0
}

// Readings says how the task goes: balls covered, cycles, whether it runs, the palms'
// contact forces, what has fallen and whether someone is in the cell.
func (b *Bench) Readings(ctx context.Context, extra map[string]interface{}) (map[string]interface{}, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	covered, total := b.w.counts()
	pct := 0.0
	if total > 0 {
		pct = 100 * float64(covered) / float64(total)
	}
	return map[string]interface{}{
		"covered":     float64(covered),
		"total":       float64(total),
		"covered_pct": pct,
		"cycle":       float64(b.cycle),
		"running":     flag(b.running),
		"force": map[string]interface{}{
			"left_n":  b.force[left],
			"right_n": b.force[right],
		},
		"fell": map[string]interface{}{
			"slab":  flag(b.w.slabFallen),
			"panel": flag(b.w.panelFallen),
			"robot": flag(b.robotDown),
			"balls": float64(b.w.fellBalls),
		},
		"alarm": map[string]interface{}{
			"person_in_cell": flag(b.w.personInCell()),
		},
	}, nil
}

// DoCommand changes the world or the task:
//
//   - {"knock": "slab"}: the slab and its balls fall to the floor beside the bench, and the
//     task pauses. {"knock": "panel"}: the panel falls flat. {"knock": "ball"}: a ball on
//     the slab's edge rolls off.
//   - {"reset": true}: everything back where it started and every ball red. The task stays
//     as it was, running or paused.
//   - {"pause": true} pauses the task; {"start": true} starts it again, unless the slab is
//     on the floor or the robot is down.
func (b *Bench) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	answer := map[string]interface{}{}
	if what, ok := cmd["knock"].(string); ok {
		switch what {
		case "slab":
			b.mu.Lock()
			b.w.knockSlab()
			b.mu.Unlock()
			b.pause("slab")
			answer["knocked"] = "slab"
		case "panel":
			b.mu.Lock()
			b.w.panelFallen = true
			b.mu.Unlock()
			answer["knocked"] = "panel"
		case "ball":
			b.mu.Lock()
			var edge []int
			for i, ball := range b.w.balls {
				if ball.edge() && !ball.fallen {
					edge = append(edge, i)
				}
			}
			if len(edge) == 0 || b.w.slabFallen {
				b.mu.Unlock()
				return nil, errors.New("no ball is on the slab's edge to roll off")
			}
			i := edge[b.rng.IntN(len(edge))]
			b.w.rollOff(i, b.rng)
			answer["knocked"] = "ball"
			answer["ball"] = fmt.Sprintf("ball-r%d-c%d", b.w.balls[i].row, b.w.balls[i].col)
			b.mu.Unlock()
		default:
			return nil, fmt.Errorf(`knock "slab", "panel" or "ball", not %q`, what)
		}
	}
	if v, ok := cmd["reset"].(bool); ok && v {
		b.mu.Lock()
		b.w.reset()
		b.touched = map[int]bool{}
		if b.pausedBy == "slab" {
			b.pausedBy = "pause"
		}
		b.mu.Unlock()
		answer["reset"] = true
	}
	if v, ok := cmd["pause"].(bool); ok && v {
		b.pause("pause")
	}
	if v, ok := cmd["start"].(bool); ok && v {
		b.command.Lock()
		b.mu.Lock()
		var refused error
		switch {
		case b.w.slabFallen:
			refused = errors.New(`the slab is on the floor: {"reset": true} first`)
		case b.robotDown:
			refused = fmt.Errorf("the robot is down (mode %s): set it to stand first", b.modeName)
		case !b.running:
			b.startLocked(time.Now())
		}
		b.mu.Unlock()
		b.command.Unlock()
		if refused != nil {
			return nil, refused
		}
	}
	if len(answer) == 0 && cmd["pause"] == nil && cmd["start"] == nil {
		return nil, errors.New(`the commands are {"knock": "slab"|"panel"|"ball"}, {"reset": true}, {"pause": true} and {"start": true}`)
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	answer["running"] = b.running
	if !b.running {
		answer["paused_by"] = b.pausedBy
	}
	answer["fell"] = map[string]interface{}{
		"slab": b.w.slabFallen, "panel": b.w.panelFallen, "robot": b.robotDown, "balls": float64(b.w.fellBalls),
	}
	return answer, nil
}

// Close stops the task and forgets the bench.
func (b *Bench) Close(ctx context.Context) error {
	b.removeHook()
	b.cancel()
	<-b.done
	unregister(b.Name().ShortName(), b)
	return nil
}

// view is the world as it is at one moment, for the other models to draw and sense.
type view struct {
	w         world
	robot     *robot
	joints    [2][]float64
	robotDown bool
	at        time.Time
}

// look is the world now.
func (b *Bench) look() view {
	b.mu.Lock()
	defer b.mu.Unlock()
	w := b.w
	w.balls = append([]ball(nil), b.w.balls...)
	return view{
		w:         w,
		robot:     b.robot,
		joints:    [2][]float64{append([]float64(nil), b.joints[0]...), append([]float64(nil), b.joints[1]...)},
		robotDown: b.robotDown,
		at:        time.Now(),
	}
}

// The benches in this process, by name, for the other models to find.
var benches = struct {
	sync.Mutex
	byName map[string]*Bench
}{byName: map[string]*Bench{}}

func register(name string, b *Bench) {
	benches.Lock()
	defer benches.Unlock()
	benches.byName[name] = b
}

func unregister(name string, b *Bench) {
	benches.Lock()
	defer benches.Unlock()
	if benches.byName[name] == b {
		delete(benches.byName, name)
	}
}

// benchNamed is the bench called `name` in this process.
func benchNamed(name string) (*Bench, error) {
	benches.Lock()
	defer benches.Unlock()
	b, ok := benches.byName[name]
	if !ok {
		return nil, fmt.Errorf("no disrupt:sim:workbench called %q runs in this module", name)
	}
	return b, nil
}

// BenchConfig is the attributes of the models that see the bench's world: which bench.
type BenchConfig struct {
	Bench string `json:"bench"`
}

func (c *BenchConfig) bench() string { return or(c.Bench, "bench") }

// Validate depends on the bench, so viam-server builds it first.
func (c *BenchConfig) Validate(path string) ([]string, []string, error) {
	return []string{c.bench()}, nil, nil
}
