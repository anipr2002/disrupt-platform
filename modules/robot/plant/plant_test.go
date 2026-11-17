package plant

import (
	"math"
	"testing"
	"time"
)

const ms = time.Millisecond

func run(m *Motor, power float64, d time.Duration) {
	for t := time.Duration(0); t < d; t += ms {
		m.Step(ms, power)
	}
}

func near(t *testing.T, got, want, within float64) {
	t.Helper()
	if math.Abs(got-want) > within {
		t.Fatalf("got %v, want %v ± %v", got, want, within)
	}
}

func TestMotorShouldSettleAtItsMaxSpeedOnFullPower(t *testing.T) {
	m := New(Params{MaxRPM: 120, TimeConstant: 50 * ms}, 1)

	run(m, 1, time.Second)

	near(t, m.Speed(), 120, 0.01)
}

func TestMotorShouldCoverTwoThirdsOfAStepInOneTimeConstant(t *testing.T) {
	m := New(Params{MaxRPM: 100, TimeConstant: 100 * ms}, 1)

	run(m, 1, 100*ms)

	near(t, m.Speed(), 100*(1-math.Exp(-1)), 0.01)
}

func TestMotorShouldNotAnswerBeforeItsDeadTime(t *testing.T) {
	m := New(Params{MaxRPM: 100, TimeConstant: 10 * ms, Delay: 30 * ms}, 1)

	run(m, 1, 29*ms)

	if m.Speed() != 0 {
		t.Fatalf("turned at %v rpm before the dead time passed", m.Speed())
	}
}

func TestMotorShouldAnswerOnceItsDeadTimeHasPassed(t *testing.T) {
	m := New(Params{MaxRPM: 100, TimeConstant: 10 * ms, Delay: 30 * ms}, 1)

	run(m, 1, 40*ms)

	if !(m.Speed() > 0) {
		t.Fatalf("still at rest after the dead time")
	}
}

func TestMotorShouldNotTurnWithinItsDeadband(t *testing.T) {
	m := New(Params{MaxRPM: 100, Deadband: 0.1}, 1)

	run(m, 0.09, time.Second)

	if m.Revolutions() != 0 {
		t.Fatalf("turned %v revolutions within the deadband", m.Revolutions())
	}
}

func TestMotorShouldScaleItsSpeedOverWhatIsLeftAboveTheDeadband(t *testing.T) {
	m := New(Params{MaxRPM: 100, Deadband: 0.2}, 1)

	run(m, 0.6, 10*ms)

	near(t, m.Speed(), 50, 1e-9)
}

func TestMotorShouldTurnBackwardsOnNegativePower(t *testing.T) {
	m := New(Params{MaxRPM: 60}, 1)

	run(m, -1, time.Second)

	near(t, m.Revolutions(), -1, 1e-6)
}

func TestMotorShouldTurnAsFarAsItsSpeedSays(t *testing.T) {
	m := New(Params{MaxRPM: 60}, 1)

	run(m, 0.5, 2*time.Second)

	near(t, m.Revolutions(), 1, 1e-6)
}

func TestMotorShouldTurnTheSameWithTheSameSeed(t *testing.T) {
	params := Params{MaxRPM: 60, TimeConstant: 20 * ms, NoiseRPM: 5}
	a, b := New(params, 7), New(params, 7)

	run(a, 0.7, time.Second)
	run(b, 0.7, time.Second)

	if a.Revolutions() != b.Revolutions() {
		t.Fatalf("%v and %v differ", a.Revolutions(), b.Revolutions())
	}
}

func TestMotorShouldNotDriftWhileAtRestWithNoise(t *testing.T) {
	m := New(Params{MaxRPM: 60, NoiseRPM: 5}, 1)

	run(m, 0, time.Second)

	if m.Revolutions() != 0 {
		t.Fatalf("drifted %v revolutions at rest", m.Revolutions())
	}
}

func TestMotorShouldClampPowerAboveFull(t *testing.T) {
	m := New(Params{MaxRPM: 60}, 1)

	run(m, 3, 10*ms)

	near(t, m.Speed(), 60, 1e-9)
}

func TestZeroShouldCountFromWhereTheMotorIsNow(t *testing.T) {
	m := New(Params{MaxRPM: 60}, 1)
	run(m, 1, time.Second)

	m.Zero()
	run(m, 1, time.Second)

	near(t, m.Revolutions(), 1, 1e-6)
}

func TestCheckShouldRefuseADeadbandOfFullPower(t *testing.T) {
	if (Params{MaxRPM: 1, Deadband: 1}).Check() == nil {
		t.Fatal("a deadband of 1 was accepted")
	}
}

func TestCheckShouldRefuseNoMaxSpeed(t *testing.T) {
	if (Params{}).Check() == nil {
		t.Fatal("a max speed of 0 was accepted")
	}
}
