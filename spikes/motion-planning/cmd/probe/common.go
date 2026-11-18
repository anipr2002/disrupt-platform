package main

import (
	"context"
	"errors"
	"fmt"
	"math"
	"sort"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/motionplan"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
	"google.golang.org/protobuf/encoding/protojson"
)

// motionName is the motion service every viam-server has without configuring one.
const motionName = "builtin"

// j0 is where an arm starts each trial: bent, away from singularities.
var j0 = []float64{0, -1.2, 1.4, -1.8, -1.57, 0}

func add(a, b []float64) []float64 {
	out := make([]float64, len(a))
	for i := range a {
		out[i] = a[i] + b[i]
	}
	return out
}

// planned is what one DoCommand {"plan": ...} gave back.
type planned struct {
	Raw     any         `json:"-"`
	Steps   [][]float64 `json:"steps"`
	Frames  []string    `json:"frames"`
	Partial any         `json:"partial,omitempty"`
	Took    float64     `json:"took_ms"`
}

// moveRequestJSON is a MoveRequest in protobuf JSON, which is what the built-in motion
// service's DoCommand "plan" takes.
func moveRequestJSON(component string, goal *referenceframe.PoseInFrame, ws *referenceframe.WorldState,
	cons *motionplan.Constraints, extra map[string]any,
) (string, error) {
	req := motion.MoveReq{ComponentName: component, Destination: goal, WorldState: ws, Constraints: cons, Extra: extra}
	p, err := req.ToProto(motionName)
	if err != nil {
		return "", err
	}
	b, err := protojson.Marshal(p)
	if rewriteRequest != nil {
		return rewriteRequest(string(b)), err
	}
	return string(b), err
}

// rewriteRequest, when set, changes each MoveRequest before it is sent. The cases use
// it to send what the Go SDK will not, such as two obstacles with one label.
var rewriteRequest func(string) string

// plan asks the motion service for a plan without running it, and reads out the steps
// of the frame called arm.
func plan(ctx context.Context, ms motion.Service, armName, component string, goal *referenceframe.PoseInFrame,
	ws *referenceframe.WorldState, cons *motionplan.Constraints,
) (*planned, error) {
	s, err := moveRequestJSON(component, goal, ws, cons, nil)
	if err != nil {
		return nil, err
	}
	t := time.Now()
	resp, err := ms.DoCommand(ctx, map[string]any{"plan": s})
	took := time.Since(t)
	if err != nil {
		return &planned{Took: millis(took)}, err
	}
	p := &planned{Raw: resp["plan"], Partial: resp["plan_partialwp"], Took: millis(took)}
	p.Steps, p.Frames, err = stepsOf(p.Raw, armName)
	return p, err
}

// stepsOf reads the joints of one frame from a trajectory as DoCommand returns it: a
// list of steps, each a map from frame name to that frame's inputs.
func stepsOf(raw any, frame string) ([][]float64, []string, error) {
	list, ok := raw.([]any)
	if !ok {
		return nil, nil, fmt.Errorf("plan is a %T, not a list", raw)
	}
	seen := map[string]bool{}
	var steps [][]float64
	for _, s := range list {
		m, ok := s.(map[string]any)
		if !ok {
			return nil, nil, fmt.Errorf("step is a %T, not a map", s)
		}
		for k, v := range m {
			n := 0
			if l, ok := v.([]any); ok {
				n = len(l)
			}
			seen[fmt.Sprintf("%s(%d)", k, n)] = true
		}
		v, ok := m[frame].([]any)
		if !ok {
			return nil, nil, fmt.Errorf("step has no inputs for %s", frame)
		}
		joints := make([]float64, len(v))
		for i, x := range v {
			f, ok := x.(float64)
			if !ok {
				return nil, nil, fmt.Errorf("input is a %T", x)
			}
			joints[i] = f
		}
		steps = append(steps, joints)
	}
	var frames []string
	for k := range seen {
		frames = append(frames, k)
	}
	sort.Strings(frames)
	return steps, frames, nil
}

// dense interpolates a path in joint space, which is how an arm moves between the
// positions it is given and how the planner checks the segments between them.
func dense(steps [][]float64, per int) [][]float64 {
	if len(steps) == 0 {
		return nil
	}
	out := [][]float64{steps[0]}
	for i := 1; i < len(steps); i++ {
		for k := 1; k <= per; k++ {
			f := float64(k) / float64(per)
			q := make([]float64, len(steps[i]))
			for j := range q {
				q[j] = steps[i-1][j] + (steps[i][j]-steps[i-1][j])*f
			}
			out = append(out, q)
		}
	}
	return out
}

// degreesBetween is the angle between two orientations.
func degreesBetween(a, b spatialmath.Orientation) float64 {
	q := spatialmath.OrientationBetween(a, b).Quaternion()
	return spatialmath.QuatToR4AA(q).Theta * 180 / math.Pi
}

// fromLine is how far p is from the segment a–b.
func fromLine(p, a, b r3.Vector) float64 {
	ab := b.Sub(a)
	t := p.Sub(a).Dot(ab) / ab.Dot(ab)
	t = math.Max(0, math.Min(1, t))
	return p.Sub(a.Add(ab.Mul(t))).Norm()
}

// pathLength is the length of the path the arm's end follows, in mm.
func pathLength(model referenceframe.Model, qs [][]float64) (float64, error) {
	total := 0.0
	var last r3.Vector
	for i, q := range qs {
		p, err := model.Transform(q)
		if err != nil {
			return 0, err
		}
		if i > 0 {
			total += p.Point().Sub(last).Norm()
		}
		last = p.Point()
	}
	return total, nil
}

// clearance is the least distance between any of the arm's geometries and the
// obstacle over the configurations, and whether any of them touch it.
func clearance(model referenceframe.Model, qs [][]float64, obstacle spatialmath.Geometry) (float64, bool, error) {
	least := math.Inf(1)
	hit := false
	for _, q := range qs {
		gif, err := model.Geometries(q)
		if err != nil {
			return 0, false, err
		}
		for _, g := range gif.Geometries() {
			d, err := g.DistanceFrom(obstacle)
			if err != nil {
				return 0, false, err
			}
			least = math.Min(least, d)
			if d <= 0 {
				hit = true
			}
		}
	}
	return least, hit, nil
}

// pose is a pose as numbers, for the JSON written out.
type pose struct {
	X, Y, Z, OX, OY, OZ, Theta float64
}

func poseOf(p spatialmath.Pose) pose {
	o := p.Orientation().OrientationVectorDegrees()
	return pose{p.Point().X, p.Point().Y, p.Point().Z, o.OX, o.OY, o.OZ, o.Theta}
}

func (p pose) spatial() spatialmath.Pose {
	return spatialmath.NewPose(r3.Vector{X: p.X, Y: p.Y, Z: p.Z},
		&spatialmath.OrientationVectorDegrees{OX: p.OX, OY: p.OY, OZ: p.OZ, Theta: p.Theta})
}

// stats are timings summed up.
type stats struct {
	N      int     `json:"n"`
	Min    float64 `json:"min"`
	Median float64 `json:"median"`
	Max    float64 `json:"max"`
}

func summarise(xs []float64) stats {
	if len(xs) == 0 {
		return stats{}
	}
	s := append([]float64(nil), xs...)
	sort.Float64s(s)
	return stats{N: len(s), Min: s[0], Median: s[len(s)/2], Max: s[len(s)-1]}
}

// putArm puts a fake arm at q, which it reaches at once.
func putArm(ctx context.Context, a arm.Arm, q []float64) error {
	return a.MoveToJointPositions(ctx, q, nil)
}

func errText(err error) string {
	if err == nil {
		return ""
	}
	return err.Error()
}

var errNoPlan = errors.New("no plan")
