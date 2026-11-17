package simencoder

import (
	"context"
	"testing"
)

// pin is a board pin that holds what it was last set to, as a fake board's does.
type pin struct {
	high bool
	duty float64
}

func (p *pin) Set(ctx context.Context, high bool, extra map[string]interface{}) error {
	p.high, p.duty = high, 0
	return nil
}
func (p *pin) Get(ctx context.Context, extra map[string]interface{}) (bool, error) {
	return p.high, nil
}
func (p *pin) PWM(ctx context.Context, extra map[string]interface{}) (float64, error) {
	return p.duty, nil
}
func (p *pin) SetPWM(ctx context.Context, duty float64, extra map[string]interface{}) error {
	p.duty = duty
	return nil
}
func (p *pin) PWMFreq(ctx context.Context, extra map[string]interface{}) (uint, error) {
	return 0, nil
}
func (p *pin) SetPWMFreq(ctx context.Context, hz uint, extra map[string]interface{}) error {
	return nil
}

func TestPowerShouldBeTheDutyWhenTheDirectionPinIsHigh(t *testing.T) {
	dir, pwm := &pin{high: true}, &pin{duty: 0.4}

	got, _ := Power(context.Background(), dir, pwm)

	if got != 0.4 {
		t.Fatalf("got %v", got)
	}
}

func TestPowerShouldBeNegativeWhenTheDirectionPinIsLow(t *testing.T) {
	dir, pwm := &pin{high: false}, &pin{duty: 0.4}

	got, _ := Power(context.Background(), dir, pwm)

	if got != -0.4 {
		t.Fatalf("got %v", got)
	}
}

func TestPowerShouldBeNoneOnceTheMotorSetsItsPWMPinLow(t *testing.T) {
	dir, pwm := &pin{high: true}, &pin{duty: 0.4}
	_ = pwm.Set(context.Background(), false, nil)

	got, _ := Power(context.Background(), dir, pwm)

	if got != 0 {
		t.Fatalf("got %v", got)
	}
}

func valid() Config {
	return Config{
		Board:            "board1",
		Pins:             Pins{Dir: "11", PWM: "13"},
		TicksPerRotation: 1000,
		MaxRPM:           120,
	}
}

func TestValidateShouldDependOnTheBoard(t *testing.T) {
	c := valid()

	deps, _, err := c.Validate("enc1")

	if err != nil || len(deps) != 1 || deps[0] != "board1" {
		t.Fatalf("got %v, %v", deps, err)
	}
}

func TestValidateShouldRefuseAMissingPin(t *testing.T) {
	c := valid()
	c.Pins.PWM = ""

	if _, _, err := c.Validate("enc1"); err == nil {
		t.Fatal("a missing PWM pin was accepted")
	}
}

func TestValidateShouldRefuseNoTicks(t *testing.T) {
	c := valid()
	c.TicksPerRotation = 0

	if _, _, err := c.Validate("enc1"); err == nil {
		t.Fatal("no ticks a turn was accepted")
	}
}

func TestValidateShouldRefuseAMotorThatCannotTurn(t *testing.T) {
	c := valid()
	c.MaxRPM = 0

	if _, _, err := c.Validate("enc1"); err == nil {
		t.Fatal("a max speed of 0 was accepted")
	}
}
