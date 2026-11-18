package sampler

import (
	"context"
	"errors"
	"testing"
)

// source answers with what it is told to, and takes `takes` nanoseconds of the clock
// to do it.
type source struct {
	name     string
	readings []Reading
	err      error
	clock    *int64
	takes    int64
}

func (s *source) Component() string { return s.name }
func (s *source) Read(ctx context.Context) ([]Reading, error) {
	*s.clock += s.takes
	return s.readings, s.err
}

func clockAt(start int64) (*int64, func() int64) {
	t := start
	return &t, func() int64 { return t }
}

func signalsOf(batch map[string]interface{}) []map[string]interface{} {
	list := batch["signals"].([]interface{})
	out := make([]map[string]interface{}, len(list))
	for i, s := range list {
		out[i] = s.(map[string]interface{})
	}
	return out
}

func TestTickShouldTimeAReadingHalfwayThroughItsCall(t *testing.T) {
	clock, now := clockAt(1_000)
	motor := &source{name: "motor1", readings: []Reading{{"position", "rev", 2.5}}, clock: clock, takes: 400}
	core := NewCore([]Source{motor}, 16, now)

	core.Tick(context.Background())

	got, _ := core.buffer.Since(0, 10)
	if len(got) != 1 || got[0].TNs != 1_200 || got[0].Value != 2.5 {
		t.Fatalf("got %+v", got)
	}
}

func TestBatchShouldGroupSamplesBySignalWithTheirDistanceFromTheFirst(t *testing.T) {
	clock, now := clockAt(1_794_958_973_967_991_000)
	motor := &source{name: "motor1", readings: []Reading{{"position", "rev", 1}, {"power", "", 0.5}}, clock: clock}
	core := NewCore([]Source{motor}, 16, now)
	core.Tick(context.Background())
	*clock += 5_000_000
	motor.readings = []Reading{{"position", "rev", 2}, {"power", "", 0.5}}
	core.Tick(context.Background())

	batch := core.Batch(0, 100)

	if batch["t0_ns"] != "1794958973967991000" || batch["next"] != 4.0 {
		t.Fatalf("t0 %v next %v", batch["t0_ns"], batch["next"])
	}
	signals := signalsOf(batch)
	if len(signals) != 2 || signals[0]["name"] != "motor1/position" || signals[0]["unit"] != "rev" {
		t.Fatalf("signals %v", signals)
	}
	dt := signals[0]["dt_ns"].([]interface{})
	values := signals[0]["values"].([]interface{})
	if dt[0] != 0.0 || dt[1] != 5_000_000.0 || values[0] != 1.0 || values[1] != 2.0 {
		t.Fatalf("dt %v values %v", dt, values)
	}
}

func TestBatchShouldGiveOnlyWhatCameAfterTheSampleAsked(t *testing.T) {
	clock, now := clockAt(0)
	motor := &source{name: "motor1", readings: []Reading{{"position", "rev", 1}}, clock: clock}
	core := NewCore([]Source{motor}, 16, now)
	core.Tick(context.Background())
	core.Tick(context.Background())

	batch := core.Batch(1, 100)

	values := signalsOf(batch)[0]["values"].([]interface{})
	if len(values) != 1 || batch["next"] != 2.0 {
		t.Fatalf("values %v next %v", values, batch["next"])
	}
}

func TestTickShouldLeaveAGapAndSayWhyWhenAComponentFails(t *testing.T) {
	clock, now := clockAt(0)
	motor := &source{name: "motor1", readings: []Reading{{"position", "rev", 1}}, clock: clock}
	core := NewCore([]Source{motor}, 16, now)
	core.Tick(context.Background())
	motor.err = errors.New("encoder is not defined")
	core.Tick(context.Background())

	batch := core.Batch(0, 100)

	values := signalsOf(batch)[0]["values"].([]interface{})
	problems := batch["problems"].(map[string]interface{})
	if len(values) != 2 || values[1] != nil || problems["motor1"] != "encoder is not defined" {
		t.Fatalf("values %v problems %v", values, problems)
	}
}

func TestBatchShouldForgetAProblemOnceTheComponentAnswersAgain(t *testing.T) {
	clock, now := clockAt(0)
	motor := &source{name: "motor1", err: errors.New("busy"), clock: clock}
	core := NewCore([]Source{motor}, 16, now)
	core.Tick(context.Background())
	motor.err, motor.readings = nil, []Reading{{"position", "rev", 1}}
	core.Tick(context.Background())

	problems := core.Batch(0, 100)["problems"].(map[string]interface{})

	if len(problems) != 0 {
		t.Fatalf("problems %v", problems)
	}
}

func TestBatchShouldSayHowManySamplesWereLost(t *testing.T) {
	clock, now := clockAt(0)
	motor := &source{name: "motor1", readings: []Reading{{"position", "rev", 1}}, clock: clock}
	core := NewCore([]Source{motor}, 2, now)
	for i := 0; i < 5; i++ {
		core.Tick(context.Background())
	}

	batch := core.Batch(0, 100)

	if batch["dropped"] != 3.0 || batch["next"] != 5.0 {
		t.Fatalf("dropped %v next %v", batch["dropped"], batch["next"])
	}
}

func TestBatchShouldStartOverWhenAskedPastTheNewestSample(t *testing.T) {
	clock, now := clockAt(0)
	motor := &source{name: "motor1", readings: []Reading{{"position", "rev", 1}}, clock: clock}
	core := NewCore([]Source{motor}, 16, now)
	core.Tick(context.Background())

	// As an app that read a sampler which then started again would ask.
	batch := core.Batch(900, 100)

	if batch["next"] != 1.0 {
		t.Fatalf("next %v", batch["next"])
	}
}

func TestBatchShouldSayTheMachinesTimeAsText(t *testing.T) {
	_, now := clockAt(1_794_958_973_967_991_123)
	core := NewCore(nil, 16, now)

	if got := core.Batch(0, 100)["now_ns"]; got != "1794958973967991123" {
		t.Fatalf("now_ns %v", got)
	}
}

func TestValidateShouldDependOnTheComponentsToSample(t *testing.T) {
	c := &Config{Components: []string{"motor1", "enc1"}}

	required, _, err := c.Validate("services.0")

	if err != nil || len(required) != 2 || required[0] != "motor1" {
		t.Fatalf("required %v, err %v", required, err)
	}
}

func TestValidateShouldRefuseNoComponentsAndTooFastARate(t *testing.T) {
	if _, _, err := (&Config{}).Validate(""); err == nil {
		t.Fatal("no components was accepted")
	}
	if _, _, err := (&Config{Components: []string{"m"}, RateHz: 5000}).Validate(""); err == nil {
		t.Fatal("5000 Hz was accepted")
	}
}
