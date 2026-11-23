package simarm

import "math"

// Profile is how the joint that goes furthest moves along one straight stretch between
// two waypoints: from rest, up to at most Speed at Acceleration, and down to rest again
// at the next waypoint. The other joints keep in step with it, so all arrive together.
type Profile struct {
	// Distance is how far the joint that goes furthest goes, in degrees.
	Distance float64
	// Speed is the fastest it may go, in degrees a second; more than zero.
	Speed float64
	// Acceleration is how fast it may speed up and slow down, in degrees a second
	// squared; zero or less for at once.
	Acceleration float64
}

// Duration is how long the stretch takes, in seconds.
func (p Profile) Duration() float64 {
	if p.Distance <= 0 {
		return 0
	}
	if p.Acceleration <= 0 {
		return p.Distance / p.Speed
	}
	ramps := p.Speed * p.Speed / p.Acceleration
	if p.Distance >= ramps {
		// Up to speed, cruise, and down again: each ramp takes Speed/Acceleration.
		return p.Distance/p.Speed + p.Speed/p.Acceleration
	}
	// Never reaches Speed: half the way speeding up, half slowing down.
	return 2 * math.Sqrt(p.Distance/p.Acceleration)
}

// Fraction is how much of the stretch is behind the joint t seconds after it began,
// from 0 to 1.
func (p Profile) Fraction(t float64) float64 {
	total := p.Duration()
	if p.Distance <= 0 || t >= total {
		return 1
	}
	if t <= 0 {
		return 0
	}
	var gone float64
	switch {
	case p.Acceleration <= 0:
		gone = p.Speed * t
	case p.Distance >= p.Speed*p.Speed/p.Acceleration:
		ramp := p.Speed / p.Acceleration
		switch {
		case t < ramp:
			gone = p.Acceleration * t * t / 2
		case t < total-ramp:
			gone = p.Speed*p.Speed/(2*p.Acceleration) + p.Speed*(t-ramp)
		default:
			left := total - t
			gone = p.Distance - p.Acceleration*left*left/2
		}
	default:
		if t < total/2 {
			gone = p.Acceleration * t * t / 2
		} else {
			left := total - t
			gone = p.Distance - p.Acceleration*left*left/2
		}
	}
	return math.Min(1, math.Max(0, gone/p.Distance))
}
