// Package plant simulates what a control loop drives: a DC motor and its load, seen
// through the speed it turns at.
//
// The model is the usual first-order one, with the two things that make real loops
// hard to tune: a dead time between power applied and the motor answering, and static
// friction, below which a motor does not turn at all. Noise on the speed stands in
// for an uneven load. It knows nothing of Viam, so it can be tested on its own.
package plant

import (
	"errors"
	"math"
	"math/rand"
	"time"
)

// Params describe a motor and its load.
type Params struct {
	// MaxRPM is the speed it settles at on full power.
	MaxRPM float64
	// TimeConstant is how long it takes to cover 63 % of a change of speed.
	TimeConstant time.Duration
	// Delay is the dead time between power applied and the motor answering.
	Delay time.Duration
	// Deadband is the power, from 0 to 1, below which the motor does not turn.
	Deadband float64
	// NoiseRPM is the standard deviation of the speed's noise.
	NoiseRPM float64
}

// Check says what is wrong with p, if anything.
func (p Params) Check() error {
	switch {
	case !(p.MaxRPM > 0):
		return errors.New("max_rpm must be more than 0")
	case p.TimeConstant < 0:
		return errors.New("time_constant_ms must not be negative")
	case p.Delay < 0:
		return errors.New("delay_ms must not be negative")
	case p.Deadband < 0 || p.Deadband >= 1:
		return errors.New("deadband must be from 0 up to, but not including, 1")
	case p.NoiseRPM < 0:
		return errors.New("noise_rpm must not be negative")
	}
	return nil
}

type applied struct {
	at    time.Duration
	power float64
}

// Motor is one simulated motor. It is not safe for use by several goroutines at once.
type Motor struct {
	params Params
	rng    *rand.Rand

	elapsed     time.Duration
	waiting     []applied
	power       float64
	speed       float64
	revolutions float64
}

// New makes a motor at rest. The same seed gives the same noise every time.
func New(params Params, seed int64) *Motor {
	return &Motor{params: params, rng: rand.New(rand.NewSource(seed))}
}

// Step moves the motor on by dt with power, from -1 to 1, applied from now on.
func (m *Motor) Step(dt time.Duration, power float64) {
	if dt <= 0 {
		return
	}
	m.elapsed += dt
	m.waiting = append(m.waiting, applied{at: m.elapsed, power: clamp(power)})
	// Power reaches the motor once the dead time has passed.
	reached := 0
	for reached < len(m.waiting) && m.waiting[reached].at <= m.elapsed-m.params.Delay {
		m.power = m.waiting[reached].power
		reached++
	}
	m.waiting = m.waiting[reached:]

	target := m.drive(m.power)
	seconds := dt.Seconds()
	share := 1.0
	if m.params.TimeConstant > 0 {
		// Exact for a constant target over the step, so the step size does not matter.
		share = 1 - math.Exp(-seconds/m.params.TimeConstant.Seconds())
	}
	m.speed += (target - m.speed) * share

	turning := m.speed
	if m.params.NoiseRPM > 0 && m.speed != 0 {
		turning += m.rng.NormFloat64() * m.params.NoiseRPM
	}
	m.revolutions += turning / 60 * seconds
}

// The speed `power` settles at, after static friction.
func (m *Motor) drive(power float64) float64 {
	magnitude := math.Abs(power)
	if magnitude <= m.params.Deadband {
		return 0
	}
	share := (magnitude - m.params.Deadband) / (1 - m.params.Deadband)
	return math.Copysign(share*m.params.MaxRPM, power)
}

// Power is the power reaching the motor now, after the dead time.
func (m *Motor) Power() float64 { return m.power }

// Speed is how fast it turns, in revolutions a minute, without noise.
func (m *Motor) Speed() float64 { return m.speed }

// Revolutions is how far it has turned since it was made or last zeroed.
func (m *Motor) Revolutions() float64 { return m.revolutions }

// Zero makes where it is now count as no revolutions.
func (m *Motor) Zero() { m.revolutions = 0 }

func clamp(power float64) float64 {
	if math.IsNaN(power) {
		return 0
	}
	return math.Max(-1, math.Min(1, power))
}
