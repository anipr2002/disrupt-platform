// Package simrover is a simulated rover: a base that moves where it is told to
// (model disrupt:sim:base) and a movement sensor that says where it is (model
// disrupt:sim:odometry), so a rover can be driven and seen moving with no hardware.
//
// viam-server's own fake base does nothing when driven, and its fake encoder never
// counts (it is started with the context of its constructor, which viam-server
// cancels), so wheeled odometry on viam-server's fakes never moves either. See
// docs/learnings.md.
//
// The base integrates the velocity it is given into a pose, exactly, as an arc for
// each stretch of constant velocity, so where it is depends only on what it was told
// and when, never on how often anyone asks.
package simrover

import (
	"math"
	"time"
)

// Pose is where a base is on the floor, as Viam's bases count it: millimetres from
// where it started, and the heading turned anticlockwise from where it started, seen
// from above, in radians. It starts facing +y, as a Viam base drives forwards along
// its own y.
type Pose struct {
	X, Y  float64
	Theta float64
}

// Twist is how a base is moving: millimetres a second forwards and degrees a second
// anticlockwise.
type Twist struct {
	Linear  float64
	Angular float64
}

// Moving says whether the twist moves the base at all.
func (t Twist) Moving() bool {
	return t.Linear != 0 || t.Angular != 0
}

// After is where a base at `p` ends up after moving at `t` for `d`.
func (p Pose) After(t Twist, d time.Duration) Pose {
	seconds := d.Seconds()
	if seconds <= 0 {
		return p
	}
	w := t.Angular * math.Pi / 180
	theta := p.Theta + w*seconds
	var x, y float64
	if math.Abs(w) < 1e-12 {
		// Forwards is +y turned by theta: (-sin, cos).
		x = p.X - t.Linear*seconds*math.Sin(p.Theta)
		y = p.Y + t.Linear*seconds*math.Cos(p.Theta)
	} else {
		r := t.Linear / w
		x = p.X + r*(math.Cos(theta)-math.Cos(p.Theta))
		y = p.Y + r*(math.Sin(theta)-math.Sin(p.Theta))
	}
	return Pose{X: x, Y: y, Theta: wrap(theta)}
}

// wrap puts a heading in [0, 2π), as viam-server's wheeled odometry keeps it.
func wrap(theta float64) float64 {
	theta = math.Mod(theta, 2*math.Pi)
	if theta < 0 {
		theta += 2 * math.Pi
	}
	return theta
}

// Motion is a base's pose over time: where it was when its velocity last changed, and
// that velocity since.
type Motion struct {
	since time.Time
	pose  Pose
	twist Twist
}

// NewMotion is a base standing still at `p` at `now`.
func NewMotion(p Pose, now time.Time) Motion {
	return Motion{since: now, pose: p}
}

// At is where the base is at `now`.
func (m Motion) At(now time.Time) Pose {
	return m.pose.After(m.twist, now.Sub(m.since))
}

// Twist is how it is moving.
func (m Motion) Twist() Twist {
	return m.twist
}

// Drive makes it move at `t` from `now` on.
func (m Motion) Drive(t Twist, now time.Time) Motion {
	return Motion{since: now, pose: m.At(now), twist: t}
}
