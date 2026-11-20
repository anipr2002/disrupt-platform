package simencoder

import "strconv"

// History is the motor's true speed, and how far it had turned, at each step of the
// simulation, for the last Kept steps, so a client can check what it measured against
// what happened. Times are the machine's clock, in nanoseconds since 1970. Not safe for
// use by several goroutines at once.
type History struct {
	times       []int64
	speeds      []float64
	revolutions []float64
	next        int
	full        bool
}

// Kept is how many steps History keeps: ten seconds at one every Step.
const Kept = 5000

// NewHistory makes an empty history of at most capacity steps.
func NewHistory(capacity int) *History {
	return &History{
		times:       make([]int64, capacity),
		speeds:      make([]float64, capacity),
		revolutions: make([]float64, capacity),
	}
}

// Record adds the speed and how far the motor had turned at tNs, in place of the
// oldest once full.
func (h *History) Record(tNs int64, rpm, revolutions float64) {
	if len(h.times) == 0 {
		return
	}
	h.times[h.next], h.speeds[h.next], h.revolutions[h.next] = tNs, rpm, revolutions
	h.next++
	if h.next == len(h.times) {
		h.next, h.full = 0, true
	}
}

// Answer is the history as DoCommand gives it: the first time as text, since a time
// in nanoseconds since 1970 is not exact as a JSON number, then each step's distance
// from it, oldest first.
func (h *History) Answer() map[string]interface{} {
	start, count := 0, h.next
	if h.full {
		start, count = h.next, len(h.times)
	}
	dt := make([]interface{}, 0, count)
	rpm := make([]interface{}, 0, count)
	revolutions := make([]interface{}, 0, count)
	var t0 int64
	for i := 0; i < count; i++ {
		at := (start + i) % len(h.times)
		if i == 0 {
			t0 = h.times[at]
		}
		dt = append(dt, float64(h.times[at]-t0))
		rpm = append(rpm, h.speeds[at])
		revolutions = append(revolutions, h.revolutions[at])
	}
	return map[string]interface{}{
		"t0_ns":       strconv.FormatInt(t0, 10),
		"dt_ns":       dt,
		"speed_rpm":   rpm,
		"revolutions": revolutions,
	}
}
