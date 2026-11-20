// Package simencoder is an encoder on a simulated motor: model disrupt:sim:encoder.
//
// It watches the pins a `gpio` motor drives on a board, a direction pin and a PWM
// pin, turns what they say into power, runs a simulated motor (see package plant) on
// it, and counts that motor's ticks. Put it under an encoded `gpio` motor on a fake
// board and viam-server's own control loop, auto-tune included, drives something that
// moves, with no hardware.
//
// viam-server 1.16.0's own fake encoder never counts while its motor runs: its
// counting starts on the context its constructor is given, which viam-server cancels
// once the constructor returns. This one counts on a context of its own.
package simencoder

import (
	"context"
	"errors"
	"math"
	"sync"
	"time"

	"go.viam.com/rdk/components/board"
	"go.viam.com/rdk/components/encoder"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"

	"disrupt/robot/plant"
)

// Model is disrupt:sim:encoder.
var Model = resource.NewModel("disrupt", "sim", "encoder")

// Step is how often the simulation reads the pins and moves on. A `gpio` motor's
// control loop runs at 100 Hz, so this sees every change it makes.
const Step = 2 * time.Millisecond

func init() {
	resource.RegisterComponent(encoder.API, Model, resource.Registration[encoder.Encoder, *Config]{
		Constructor: New,
	})
}

// Pins name the board's pins the motor drives, as in the `gpio` motor's own `pins`.
type Pins struct {
	Dir string `json:"dir"`
	PWM string `json:"pwm"`
}

// Config describes the encoder and the motor it simulates.
type Config struct {
	Board            string  `json:"board"`
	Pins             Pins    `json:"pins"`
	TicksPerRotation int     `json:"ticks_per_rotation"`
	MaxRPM           float64 `json:"max_rpm"`
	TimeConstantMS   float64 `json:"time_constant_ms,omitempty"`
	DelayMS          float64 `json:"delay_ms,omitempty"`
	Deadband         float64 `json:"deadband,omitempty"`
	NoiseRPM         float64 `json:"noise_rpm,omitempty"`
	Seed             int64   `json:"seed,omitempty"`
}

func (c *Config) params() plant.Params {
	return plant.Params{
		MaxRPM:       c.MaxRPM,
		TimeConstant: time.Duration(c.TimeConstantMS * float64(time.Millisecond)),
		Delay:        time.Duration(c.DelayMS * float64(time.Millisecond)),
		Deadband:     c.Deadband,
		NoiseRPM:     c.NoiseRPM,
	}
}

// Validate checks the configuration and names the board it depends on.
func (c *Config) Validate(path string) ([]string, []string, error) {
	switch {
	case c.Board == "":
		return nil, nil, errors.New("board is needed: the one the motor drives")
	case c.Pins.Dir == "" || c.Pins.PWM == "":
		return nil, nil, errors.New("pins.dir and pins.pwm are needed: the motor's direction and PWM pins")
	case c.TicksPerRotation <= 0:
		return nil, nil, errors.New("ticks_per_rotation must be more than 0")
	}
	if err := c.params().Check(); err != nil {
		return nil, nil, err
	}
	return []string{c.Board}, nil, nil
}

// Encoder counts the ticks of a simulated motor.
type Encoder struct {
	resource.Named
	resource.AlwaysRebuild

	dir, pwm board.GPIOPin
	ticks    float64
	logger   logging.Logger

	mu      sync.Mutex
	motor   *plant.Motor
	history *History

	cancel  context.CancelFunc
	running sync.WaitGroup
}

// New builds the encoder and starts its simulation.
func New(
	ctx context.Context,
	deps resource.Dependencies,
	conf resource.Config,
	logger logging.Logger,
) (encoder.Encoder, error) {
	c, err := resource.NativeConfig[*Config](conf)
	if err != nil {
		return nil, err
	}
	b, err := board.FromProvider(deps, c.Board)
	if err != nil {
		return nil, err
	}
	dir, err := b.GPIOPinByName(c.Pins.Dir)
	if err != nil {
		return nil, err
	}
	pwm, err := b.GPIOPinByName(c.Pins.PWM)
	if err != nil {
		return nil, err
	}
	e := &Encoder{
		Named:   conf.ResourceName().AsNamed(),
		dir:     dir,
		pwm:     pwm,
		ticks:   float64(c.TicksPerRotation),
		logger:  logger,
		motor:   plant.New(c.params(), c.Seed),
		history: NewHistory(Kept),
	}
	// Not ctx: viam-server cancels that one as soon as this returns.
	running, cancel := context.WithCancel(context.Background())
	e.cancel = cancel
	e.running.Add(1)
	go e.simulate(running)
	return e, nil
}

// Power reads the power the motor's pins say is applied: the PWM duty, signed by the
// direction pin, high for forwards. A `gpio` motor turning off sets its PWM pin low,
// which the board reads back as a duty of 0.
func Power(ctx context.Context, dir, pwm board.GPIOPin) (float64, error) {
	duty, err := pwm.PWM(ctx, nil)
	if err != nil {
		return 0, err
	}
	forwards, err := dir.Get(ctx, nil)
	if err != nil {
		return 0, err
	}
	if !forwards {
		duty = -duty
	}
	return duty, nil
}

func (e *Encoder) simulate(ctx context.Context) {
	defer e.running.Done()
	ticker := time.NewTicker(Step)
	defer ticker.Stop()
	last := time.Now()
	power := 0.0
	warned := false
	for {
		select {
		case <-ctx.Done():
			return
		case now := <-ticker.C:
			read, err := Power(ctx, e.dir, e.pwm)
			switch {
			case err == nil:
				power = read
				warned = false
			case ctx.Err() != nil:
				return
			case !warned:
				// Kept going on the last power read, as a motor would.
				e.logger.Warnw("could not read the motor's pins", "error", err)
				warned = true
			}
			// A stall of the process is not a jump of the motor.
			dt := min(now.Sub(last), 50*time.Millisecond)
			last = now
			e.mu.Lock()
			e.motor.Step(dt, power)
			e.history.Record(now.UnixNano(), e.motor.Speed(), e.motor.Revolutions())
			e.mu.Unlock()
		}
	}
}

// Position is how far the motor has turned, in whole ticks.
func (e *Encoder) Position(
	ctx context.Context,
	positionType encoder.PositionType,
	extra map[string]interface{},
) (float64, encoder.PositionType, error) {
	if positionType == encoder.PositionTypeDegrees {
		return 0, encoder.PositionTypeUnspecified, encoder.NewPositionTypeUnsupportedError(positionType)
	}
	e.mu.Lock()
	defer e.mu.Unlock()
	return math.Floor(e.motor.Revolutions() * e.ticks), encoder.PositionTypeTicks, nil
}

// ResetPosition makes where the motor is now count as no ticks.
func (e *Encoder) ResetPosition(ctx context.Context, extra map[string]interface{}) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.motor.Zero()
	return nil
}

// Properties says the encoder counts ticks.
func (e *Encoder) Properties(ctx context.Context, extra map[string]interface{}) (encoder.Properties, error) {
	return encoder.Properties{TicksCountSupported: true}, nil
}

// DoCommand answers {"state": true} with what the simulation knows and an encoder
// cannot say: the power reaching the motor, its true speed and how far it has turned.
// {"history": true} gives its true speed and how far it had turned at each step of
// the last ten seconds, to check a measured speed against (see History).
func (e *Encoder) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if _, ok := cmd["history"]; ok {
		return e.history.Answer(), nil
	}
	if _, ok := cmd["state"]; !ok {
		return nil, errors.New(`unknown command; try {"state": true} or {"history": true}`)
	}
	return map[string]interface{}{
		"power":       e.motor.Power(),
		"speed_rpm":   e.motor.Speed(),
		"revolutions": e.motor.Revolutions(),
	}, nil
}

// Close stops the simulation.
func (e *Encoder) Close(ctx context.Context) error {
	e.cancel()
	e.running.Wait()
	return nil
}
