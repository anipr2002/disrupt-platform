// Package simclock is a sensor that reads the machine's clock: model disrupt:sim:clock.
//
// Its one reading, `unix_ms`, is the machine's clock at the moment it is read, in
// milliseconds since 1970. A sample of it should therefore equal the time it is
// stamped with, and the difference is exactly how far that time is wrong: a check of
// how well a machine's times line up with this app's, needing no hardware.
package simclock

import (
	"context"
	"time"

	"go.viam.com/rdk/components/sensor"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
)

// Model is disrupt:sim:clock.
var Model = resource.NewModel("disrupt", "sim", "clock")

func init() {
	resource.RegisterComponent(sensor.API, Model, resource.Registration[sensor.Sensor, resource.NoNativeConfig]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (sensor.Sensor, error) {
			return New(conf.ResourceName(), func() time.Time { return time.Now() }), nil
		},
	})
}

// Clock is the sensor.
type Clock struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	now func() time.Time
}

// New reads `now` each time it is asked.
func New(name resource.Name, now func() time.Time) *Clock {
	return &Clock{Named: name.AsNamed(), now: now}
}

// Readings gives the clock in milliseconds since 1970, to the microsecond and better:
// a 64-bit float holds today's time in milliseconds to about a quarter of a
// microsecond.
func (c *Clock) Readings(ctx context.Context, extra map[string]interface{}) (map[string]interface{}, error) {
	return map[string]interface{}{"unix_ms": float64(c.now().UnixNano()) / 1e6}, nil
}
