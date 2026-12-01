package workbench

import (
	"context"
	"math"
	"math/rand/v2"
	"sync"
	"time"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/components/sensor"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// RadarModel is disrupt:sim:radar.
var RadarModel = resource.NewModel("disrupt", "sim", "radar")

// The radar's field of view and range, and how much its measurements wander.
const (
	radarFovDeg     = 120.0
	radarRangeM     = 8.0
	radarRangeNoise = 0.03 // metres, one standard deviation
	radarBearing    = 0.6  // degrees
	radarSpeed      = 0.04 // metres a second
	radarRCS        = 1.2  // dB
	radarDetect     = 0.98 // the chance a target in view is reported in a reading
)

func init() {
	resource.RegisterComponent(sensor.API, RadarModel, resource.Registration[sensor.Sensor, *BenchConfig]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (sensor.Sensor, error) {
			c, err := resource.NativeConfig[*BenchConfig](conf)
			if err != nil {
				return nil, err
			}
			place, err := placeOf(conf)
			if err != nil {
				return nil, err
			}
			return NewRadar(conf.ResourceName(), c.bench(), place), nil
		},
	})
}

// Radar is the safety radar on the bench's front edge, looking along its frame's +x.
type Radar struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	bench string
	place spatialmath.Pose

	mu  sync.Mutex
	rng *rand.Rand
}

// NewRadar is a radar at `place` in the world.
func NewRadar(name resource.Name, bench string, place spatialmath.Pose) *Radar {
	seed := uint64(time.Now().UnixNano())
	return &Radar{Named: name.AsNamed(), bench: bench, place: place, rng: rand.New(rand.NewPCG(seed, 11))}
}

// target is something the radar may see: where its nearest face is, how it moves, and
// how strongly it reflects.
type target struct {
	at  r3.Vector
	vel r3.Vector
	rcs float64 // dBsm
}

// nearestOn is the point of box b's outline, seen from above, nearest p, at p's height
// within the box.
func nearestOn(b box, p r3.Vector) r3.Vector {
	l := b.local(p)
	l.X = math.Max(-b.half.X, math.Min(b.half.X, l.X))
	l.Y = math.Max(-b.half.Y, math.Min(b.half.Y, l.Y))
	l.Z = math.Max(-b.half.Z, math.Min(b.half.Z, l.Z))
	return b.world(l)
}

// targets are the radar's four slots: the person, the cart, the pallet, and the panel or a
// slab on the floor, whichever is in view and nearer.
func (r *Radar) targets(v view) [4]*target {
	o := r.place.Point()
	var out [4]*target
	p := v.w.person
	toRadar := r3.Vector{X: o.X - p.at.X, Y: o.Y - p.at.Y}
	if toRadar.Norm() > 1 {
		toRadar = toRadar.Normalize()
	}
	chest := p.at.Add(toRadar.Mul(personR * 0.7)).Add(r3.Vector{Z: 1100})
	out[0] = &target{at: chest, vel: p.vel, rcs: -2 + 1.5*math.Sin(p.stride)}
	out[1] = &target{at: nearestOn(cart, o), rcs: 9}
	out[2] = &target{at: nearestOn(pallet, o), rcs: 1}
	var other *target
	for _, b := range []struct {
		box  box
		show bool
		rcs  float64
	}{{v.w.panel(), true, 4}, {v.w.slab(), v.w.slabFallen, 2}} {
		if !b.show {
			continue
		}
		t := &target{at: nearestOn(b.box, o), rcs: b.rcs}
		if _, _, ok := r.sees(t); ok && (other == nil || t.at.Sub(o).Norm() < other.at.Sub(o).Norm()) {
			other = t
		}
	}
	out[3] = other
	return out
}

// sees is where `t` is from the radar, in metres and degrees anticlockwise from its +x
// seen from above, and whether that is within its field of view and range.
func (r *Radar) sees(t *target) (float64, float64, bool) {
	l := spatialmath.PoseBetween(r.place, spatialmath.NewPoseFromPoint(t.at)).Point()
	rng := l.Norm() / 1000
	bearing := math.Atan2(l.Y, l.X) * 180 / math.Pi
	return rng, bearing, l.X > 0 && math.Abs(bearing) <= radarFovDeg/2 && rng <= radarRangeM
}

// Readings are what the radar reports now: its field of view and range, how many targets
// it sees and how near the nearest is, and four slots t1 to t4, each present or not, with
// range, bearing, radial speed (negative approaching) and radar cross-section.
func (r *Radar) Readings(ctx context.Context, extra map[string]interface{}) (map[string]interface{}, error) {
	b, err := benchNamed(r.bench)
	if err != nil {
		return nil, err
	}
	v := b.look()
	r.mu.Lock()
	defer r.mu.Unlock()
	o := r.place.Point()
	out := map[string]interface{}{"fov_deg": radarFovDeg, "max_range_m": radarRangeM}
	count, nearest := 0, 0.0
	for i, t := range r.targets(v) {
		slot := map[string]interface{}{"present": 0.0, "range_m": 0.0, "bearing_deg": 0.0, "speed_mps": 0.0, "rcs_dbsm": 0.0}
		if t != nil {
			rng, bearing, ok := r.sees(t)
			if ok && r.rng.Float64() < radarDetect {
				los := t.at.Sub(o).Normalize()
				speed := t.vel.Dot(los) / 1000
				rng += r.rng.NormFloat64() * radarRangeNoise
				slot["present"] = 1.0
				slot["range_m"] = rng
				slot["bearing_deg"] = bearing + r.rng.NormFloat64()*radarBearing
				slot["speed_mps"] = speed + r.rng.NormFloat64()*radarSpeed
				slot["rcs_dbsm"] = t.rcs + r.rng.NormFloat64()*radarRCS
				count++
				if nearest == 0 || rng < nearest {
					nearest = rng
				}
			}
		}
		out[[]string{"t1", "t2", "t3", "t4"}[i]] = slot
	}
	out["targets"] = float64(count)
	out["nearest_m"] = nearest
	return out, nil
}
