package simencoder

import "testing"

func TestHistoryShouldGiveEachSpeedAtItsTimeOldestFirst(t *testing.T) {
	h := NewHistory(4)
	h.Record(1_000, 10, 0.5)
	h.Record(3_000, 20, 0.75)

	got := h.Answer()

	if got["t0_ns"] != "1000" {
		t.Fatalf("t0_ns is %v", got["t0_ns"])
	}
	dt, rpm := got["dt_ns"].([]interface{}), got["speed_rpm"].([]interface{})
	if len(dt) != 2 || dt[0] != 0.0 || dt[1] != 2_000.0 || rpm[0] != 10.0 || rpm[1] != 20.0 {
		t.Fatalf("dt_ns %v, speed_rpm %v", dt, rpm)
	}
}

func TestHistoryShouldKeepOnlyTheNewestOnceFull(t *testing.T) {
	h := NewHistory(3)
	for i := int64(1); i <= 5; i++ {
		h.Record(i*1_000, float64(i), 0)
	}

	got := h.Answer()

	rpm := got["speed_rpm"].([]interface{})
	if got["t0_ns"] != "3000" || len(rpm) != 3 || rpm[0] != 3.0 || rpm[2] != 5.0 {
		t.Fatalf("t0_ns %v, speed_rpm %v", got["t0_ns"], rpm)
	}
}

func TestHistoryShouldAnswerWithNothingBeforeAnyStep(t *testing.T) {
	got := NewHistory(3).Answer()

	if len(got["dt_ns"].([]interface{})) != 0 {
		t.Fatalf("got %v", got)
	}
}

func TestHistoryShouldGiveHowFarTheMotorHadTurnedAtEachStep(t *testing.T) {
	h := NewHistory(4)
	h.Record(1_000, 10, 0.5)
	h.Record(3_000, 20, 0.75)

	got := h.Answer()

	revolutions := got["revolutions"].([]interface{})
	if len(revolutions) != 2 || revolutions[0] != 0.5 || revolutions[1] != 0.75 {
		t.Fatalf("revolutions %v", revolutions)
	}
}
