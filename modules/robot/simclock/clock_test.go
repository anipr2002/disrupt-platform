package simclock

import (
	"context"
	"math"
	"testing"
	"time"

	"go.viam.com/rdk/components/sensor"
)

func TestReadingsShouldGiveTheClockInMilliseconds(t *testing.T) {
	at := time.Unix(1_794_958_973, 967_991_123)
	c := New(sensor.Named("clock1"), func() time.Time { return at })

	got, err := c.Readings(context.Background(), nil)

	ms, ok := got["unix_ms"].(float64)
	// A 64-bit float holds today's time in milliseconds to about a quarter of a
	// microsecond.
	if err != nil || !ok || math.Abs(ms-1_794_958_973_967.991123) > 0.001 {
		t.Fatalf("got %v, %v", got, err)
	}
}
