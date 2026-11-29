package workbench

import (
	"errors"
	"fmt"
	"math"
	"strings"

	"github.com/golang/geo/r3"
	commonpb "go.viam.com/api/common/v1"

	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/spatialmath"

	"disrupt/robot/simhumanoid"
)

// RobotPlace is where the robot's body frame (its pelvis) is in the world, in millimetres,
// and which way it faces, in degrees anticlockwise from +x about z. It must be the body
// component's frame in the machine's configuration: setup.sh writes both from one place.
type RobotPlace struct {
	X      float64 `json:"x"`
	Y      float64 `json:"y"`
	Z      float64 `json:"z"`
	YawDeg float64 `json:"yaw_deg"`
}

func (p RobotPlace) pose() spatialmath.Pose {
	return spatialmath.NewPose(r3.Vector{X: p.X, Y: p.Y, Z: p.Z},
		&spatialmath.OrientationVectorDegrees{OZ: 1, Theta: p.YawDeg})
}

// The sides, as indices.
const (
	left  = 0
	right = 1
)

var sideNames = [2]string{"left", "right"}

// palmHalf is half a palm's thickness: the palm's frame is this far above what it rests
// on.
const palmHalf = 15.0

// palmNormal is the way each palm faces in its hand's frame: inwards, towards the body's
// middle, as the G1's do with the elbows bent and the hands forwards.
var palmNormal = [2]r3.Vector{{Y: -1}, {Y: 1}}

// robot is the G1's kinematics where it stands.
type robot struct {
	place      spatialmath.Pose // the pelvis in the world
	body       referenceframe.Model
	bodyJoints []float64
	torso      spatialmath.Pose // torso_link in the pelvis's frame
	arms       [2]referenceframe.Model
	limits     [2][]referenceframe.Limit
}

func newRobot(place RobotPlace, bodyJoints []float64) (*robot, error) {
	body, err := simhumanoid.BodyKinematics("body")
	if err != nil {
		return nil, err
	}
	if len(bodyJoints) != len(body.DoF()) {
		return nil, fmt.Errorf("the body has %d joints, not %d", len(body.DoF()), len(bodyJoints))
	}
	torso, err := body.Transform(bodyJoints)
	if err != nil {
		return nil, err
	}
	r := &robot{place: place.pose(), body: body, bodyJoints: bodyJoints, torso: torso}
	for side, name := range sideNames {
		m, err := simhumanoid.ArmKinematics(name, name+"-arm")
		if err != nil {
			return nil, err
		}
		r.arms[side] = m
		r.limits[side] = m.DoF()
	}
	return r, nil
}

// toPelvis is a world point in the pelvis's frame.
func (r *robot) toPelvis(p r3.Vector) r3.Vector {
	return spatialmath.PoseBetween(r.place, spatialmath.NewPoseFromPoint(p)).Point()
}

// toWorld is a point in the pelvis's frame in the world.
func (r *robot) toWorld(p r3.Vector) r3.Vector {
	return spatialmath.Compose(r.place, spatialmath.NewPoseFromPoint(p)).Point()
}

// palmInPelvis is where a palm is, and how it is turned, in the pelvis's frame; nil for
// joints of the wrong length. Joints out of their limits still give a pose.
func (r *robot) palmInPelvis(side int, q []float64) spatialmath.Pose {
	p, _ := r.arms[side].Transform(q)
	if p == nil {
		return nil
	}
	return spatialmath.Compose(r.torso, p)
}

// palm is where a palm is in the world, and false for joints of the wrong length.
func (r *robot) palm(side int, q []float64) (r3.Vector, bool) {
	p := r.palmInPelvis(side, q)
	if p == nil {
		return r3.Vector{}, false
	}
	return spatialmath.Compose(r.place, p).Point(), true
}

// limb is one part of the robot to draw: a capsule from a to b, a box, or a sphere at a
// (r only).
type limb struct {
	kind   int // capsuleLimb, boxLimb, sphereLimb
	a, b   r3.Vector
	r      float64
	box    box
	colour rgb
}

const (
	capsuleLimb = iota
	boxLimb
	sphereLimb
)

// The robot's colours in the camera's picture.
var (
	shellGrey = rgb{206, 208, 212}
	handInk   = rgb{48, 48, 54}
	jointGrey = rgb{150, 152, 158}
)

// limbs is the robot's shapes in the world with its arms at `q`: the shapes its
// kinematics carry, then the shoulders, the hands and the head, which they do not.
func (r *robot) limbs(q [2][]float64) []limb {
	var out []limb
	byLink := map[string]limb{}
	add := func(base spatialmath.Pose, shapes *referenceframe.GeometriesInFrame) {
		for _, g := range shapes.Geometries() {
			pose := spatialmath.Compose(base, g.Pose())
			l := limbOf(g.ToProtobuf(), pose)
			out = append(out, l)
			label := g.Label()
			if i := strings.LastIndex(label, ":"); i >= 0 {
				label = label[i+1:]
			}
			byLink[label] = l
		}
	}
	if shapes, err := r.body.Geometries(r.bodyJoints); err == nil {
		add(r.place, shapes)
	}
	// The kinematics' shapes leave gaps at the hips, knees, ankles and waist, where links
	// carry no shape; joints fill them.
	inPelvis := func(p r3.Vector) r3.Vector {
		return spatialmath.Compose(r.place, spatialmath.NewPoseFromPoint(p)).Point()
	}
	upper := func(l limb) r3.Vector {
		if l.a.Z > l.b.Z {
			return l.a
		}
		return l.b
	}
	lower := func(l limb) r3.Vector {
		if l.a.Z > l.b.Z {
			return l.b
		}
		return l.a
	}
	for i, side := range sideNames {
		y := 64.452
		if i == right {
			y = -y
		}
		thigh, okThigh := byLink[side+"_hip_yaw_link"]
		shin, okShin := byLink[side+"_knee_link"]
		foot, okFoot := byLink[side+"_ankle_roll_link"]
		if !okThigh || !okShin || !okFoot {
			continue
		}
		top := foot.box.world(r3.Vector{X: -0.15 * foot.box.half.X, Z: foot.box.half.Z})
		out = append(out,
			limb{kind: capsuleLimb, a: inPelvis(r3.Vector{Y: y, Z: -70}), b: upper(thigh), r: 46, colour: jointGrey},
			limb{kind: capsuleLimb, a: lower(thigh), b: upper(shin), r: 41, colour: jointGrey},
			limb{kind: capsuleLimb, a: lower(shin), b: top, r: 30, colour: jointGrey})
	}
	out = append(out, limb{kind: capsuleLimb, a: inPelvis(r3.Vector{Z: -20}),
		b: spatialmath.Compose(r.place, spatialmath.Compose(r.torso, spatialmath.NewPoseFromPoint(r3.Vector{Z: 60}))).Point(),
		r: 62, colour: jointGrey})
	torsoWorld := spatialmath.Compose(r.place, r.torso)
	at := func(p r3.Vector) r3.Vector {
		return spatialmath.Compose(torsoWorld, spatialmath.NewPoseFromPoint(p)).Point()
	}
	for side := range sideNames {
		if len(q[side]) != len(r.limits[side]) {
			continue
		}
		if shapes, err := r.arms[side].Geometries(q[side]); err == nil && shapes != nil {
			add(torsoWorld, shapes)
		}
		y := 100.0
		if side == right {
			y = -100
		}
		out = append(out, limb{kind: sphereLimb, a: at(r3.Vector{X: 4, Y: y, Z: 245}), r: 42, colour: shellGrey})
		palm := r.palmInPelvis(side, q[side])
		if palm == nil {
			continue
		}
		world := spatialmath.Compose(r.place, palm)
		along := world.Orientation().RotationMatrix().Col(0)
		c := world.Point()
		out = append(out,
			limb{kind: sphereLimb, a: c.Sub(along.Mul(95)), r: 30, colour: jointGrey},
			limb{kind: capsuleLimb, a: c.Sub(along.Mul(55)), b: c.Add(along.Mul(70)), r: 30, colour: handInk})
	}
	head := at(r3.Vector{X: 10, Z: 440})
	face := at(r3.Vector{X: 45, Z: 440})
	out = append(out,
		limb{kind: capsuleLimb, a: at(r3.Vector{Z: 300}), b: at(r3.Vector{Z: 380}), r: 45, colour: jointGrey},
		limb{kind: sphereLimb, a: head, r: 88, colour: shellGrey},
		limb{kind: sphereLimb, a: face, r: 62, colour: handInk})
	return out
}

// limbOf is a shape from the kinematics, placed at `pose`, as a limb.
func limbOf(g *commonpb.Geometry, pose spatialmath.Pose) limb {
	rot := pose.Orientation().RotationMatrix()
	c := pose.Point()
	switch {
	case g.GetCapsule() != nil:
		capsule := g.GetCapsule()
		half := math.Max(0, capsule.LengthMm/2-capsule.RadiusMm)
		axis := rot.Col(2)
		return limb{kind: capsuleLimb, a: c.Sub(axis.Mul(half)), b: c.Add(axis.Mul(half)),
			r: capsule.RadiusMm, colour: shellGrey}
	case g.GetSphere() != nil:
		return limb{kind: sphereLimb, a: c, r: g.GetSphere().RadiusMm, colour: shellGrey}
	default:
		d := g.GetBox().GetDimsMm()
		colour := shellGrey
		if d.GetZ() < 60 {
			colour = jointGrey // the feet
		}
		return limb{kind: boxLimb, box: box{c: c, ax: [3]r3.Vector{rot.Col(0), rot.Col(1), rot.Col(2)},
			half: r3.Vector{X: d.GetX() / 2, Y: d.GetY() / 2, Z: d.GetZ() / 2}, colour: colour}, colour: colour}
	}
}

// ik finds joints that put a palm at `target`, in the pelvis's frame, facing down with
// its fingers level, starting from `start`. It answers how far from the target the palm
// ends, in millimetres.
func (r *robot) ik(side int, start []float64, target r3.Vector) ([]float64, float64) {
	lim := r.limits[side]
	rest := restPose(side)
	residual := func(q []float64, out []float64) []float64 {
		out = out[:0]
		p := r.palmInPelvis(side, q)
		if p == nil {
			for range 8 + len(q) {
				out = append(out, 1e6)
			}
			return out
		}
		rot := p.Orientation().RotationMatrix()
		e := p.Point().Sub(target)
		n := rot.Mul(palmNormal[side])
		x := rot.Col(0)
		out = append(out, 3*e.X, 3*e.Y, 3*e.Z,
			80*n.X, 80*n.Y, 80*(n.Z+1), 40*x.Z, 5*x.Y)
		for j := range q {
			out = append(out, 2*(q[j]-rest[j]))
		}
		return out
	}
	sq := func(v []float64) float64 {
		s := 0.0
		for _, x := range v {
			s += x * x
		}
		return s
	}
	n := len(start)
	q := append([]float64(nil), start...)
	res := residual(q, nil)
	cost := sq(res)
	lambda := 1.0
	jac := make([][]float64, n)
	moved := make([]float64, n)
	var tmp []float64
	for it := 0; it < 200 && lambda < 1e7; it++ {
		for j := 0; j < n; j++ {
			copy(moved, q)
			moved[j] += 1e-5
			tmp = residual(moved, tmp)
			if jac[j] == nil {
				jac[j] = make([]float64, len(res))
			}
			for i := range res {
				jac[j][i] = (tmp[i] - res[i]) / 1e-5
			}
		}
		a := make([][]float64, n)
		b := make([]float64, n)
		for i := 0; i < n; i++ {
			a[i] = make([]float64, n)
			for j := 0; j < n; j++ {
				for k := range res {
					a[i][j] += jac[i][k] * jac[j][k]
				}
			}
			a[i][i] += lambda
			for k := range res {
				b[i] -= jac[i][k] * res[k]
			}
		}
		d, err := solve(a, b)
		if err != nil {
			lambda *= 4
			continue
		}
		next := make([]float64, n)
		for j := range q {
			next[j] = math.Max(lim[j].Min, math.Min(lim[j].Max, q[j]+d[j]))
		}
		nextRes := residual(next, nil)
		nextCost := sq(nextRes)
		if nextCost < cost {
			done := cost-nextCost < 1e-6*cost
			q, res, cost = next, nextRes, nextCost
			lambda = math.Max(lambda/3, 1e-4)
			if done {
				break
			}
		} else {
			lambda *= 4
		}
	}
	p := r.palmInPelvis(side, q)
	if p == nil {
		return q, math.Inf(1)
	}
	return q, p.Point().Sub(target).Norm()
}

// restPose is how each arm is held when nothing else matters: forwards and bent, the palm
// turned down. The inverse kinematics leans towards it.
func restPose(side int) []float64 {
	if side == left {
		return []float64{-0.6, 0.2, 0, 0.3, 1.2, 0, 0}
	}
	return []float64{-0.6, -0.2, 0, 0.3, -1.2, 0, 0}
}

// starts are the places the inverse kinematics tries from when the last answer does not
// lead to the target.
func starts(side int) [][]float64 {
	s := 1.0
	if side == right {
		s = -1
	}
	return [][]float64{
		restPose(side),
		{-1.0, 0, -0.5 * s, 0, 1.2 * s, 0, 0},
		{-0.8, -0.3 * s, 0.3 * s, 0.5, 1.5 * s, 0, 0},
		{-1.2, 0.4 * s, -0.8 * s, 0.8, 1.0 * s, 0.3, 0},
	}
}

// reach is ik from `from`, and from the other starts if that misses by more than a few
// millimetres, keeping the answer that misses least.
func (r *robot) reach(side int, from []float64, target r3.Vector) ([]float64, float64) {
	q, miss := r.ik(side, from, target)
	if miss < 4 {
		// Near enough: keep to the arm's way of reaching, so it does not flip.
		return q, miss
	}
	for _, s := range starts(side) {
		q2, miss2 := r.ik(side, s, target)
		if miss2 < miss {
			q, miss = q2, miss2
		}
	}
	return q, miss
}

// solve solves a·x = b by Gaussian elimination with partial pivoting.
func solve(a [][]float64, b []float64) ([]float64, error) {
	n := len(b)
	for i := 0; i < n; i++ {
		p := i
		for k := i + 1; k < n; k++ {
			if math.Abs(a[k][i]) > math.Abs(a[p][i]) {
				p = k
			}
		}
		if math.Abs(a[p][i]) < 1e-12 {
			return nil, errors.New("singular")
		}
		a[i], a[p] = a[p], a[i]
		b[i], b[p] = b[p], b[i]
		for k := i + 1; k < n; k++ {
			f := a[k][i] / a[i][i]
			for j := i; j < n; j++ {
				a[k][j] -= f * a[i][j]
			}
			b[k] -= f * b[i]
		}
	}
	x := make([]float64, n)
	for i := n - 1; i >= 0; i-- {
		s := b[i]
		for j := i + 1; j < n; j++ {
			s -= a[i][j] * x[j]
		}
		x[i] = s / a[i][i]
	}
	return x, nil
}

// The task's strokes, in the pelvis's frame: both palms move together, handSpacing apart
// across the body, sweeping each row of balls they can reach in turn, from the nearest
// out, back and forth, then lift and go back to the first.
const (
	handSpacing = 210.0 // millimetres between the palms, across the body
	nearest     = 200.0 // the nearest a row is swept, ahead of the pelvis
	farthest    = 430.0 // the farthest
	lift        = 70.0  // how high the palms lift to go back
	press       = 3.0   // how far into the ball tops the palms are aimed
	sweepSpeed  = 100.0 // millimetres a second along a stroke
	liftSpeed   = 120.0 // up and down
	travelSpeed = 180.0 // lifted, going back
	tick        = 0.05  // seconds between commands
	reachedBy   = 35.0  // a ball is counted as reachable when a planned palm passes this near
)

// pass is one pass over the slab, as joints for both arms every tick: from the palms
// lifted over the first row, down, along every row, up, and back.
type pass struct {
	joints [][2][]float64
	down   []bool // the palms are meant to be on the balls
	reach  []int  // the balls the palms pass over
	rows   int
	worst  float64 // the farthest any palm was planned from its target, mm
	jump   float64 // the largest change of any joint between ticks, radians
}

// planPass works out a pass for the robot where it stands, over the balls `balls` (their
// centres in the world, on the slab, as the world starts).
func (r *robot) planPass(balls []r3.Vector) (*pass, error) {
	// The rows' distances ahead of the pelvis, from the balls within the palms' sweep.
	sum := map[int]float64{}
	count := map[int]int{}
	for i, c := range balls {
		p := r.toPelvis(c)
		if math.Abs(p.Y) > handSpacing {
			continue
		}
		row := i / columns
		sum[row] += p.X
		count[row]++
	}
	var ahead []float64
	for row := 0; row < rows; row++ {
		if count[row] == 0 {
			continue
		}
		d := sum[row] / float64(count[row])
		if d >= nearest && d <= farthest {
			ahead = append(ahead, d)
		}
	}
	if len(ahead) == 0 {
		return nil, errors.New("the robot stands where its palms reach no row of balls: move it to the bench's edge")
	}
	for i := 1; i < len(ahead); i++ {
		for j := i; j > 0 && ahead[j] < ahead[j-1]; j-- {
			ahead[j], ahead[j-1] = ahead[j-1], ahead[j]
		}
	}
	z := r.toPelvis(r3.Vector{Z: slabTop + 2*ballR + palmHalf - press}).Z
	// The path: u across the body, d ahead, h above the balls.
	type point struct{ u, d, h float64 }
	half := handSpacing / 2
	path := []point{{-half, ahead[0], lift}, {-half, ahead[0], 0}}
	u := -half
	for i, d := range ahead {
		if i > 0 {
			path = append(path, point{u, d, 0})
		}
		u = -u
		path = append(path, point{u, d, 0})
	}
	path = append(path, point{u, ahead[len(ahead)-1], lift}, point{-half, ahead[0], lift})
	// Sampled every tick at each stretch's speed.
	type sample struct {
		point
		down bool
	}
	var samples []sample
	for i := 1; i < len(path); i++ {
		a, b := path[i-1], path[i]
		dist := math.Sqrt((b.u-a.u)*(b.u-a.u) + (b.d-a.d)*(b.d-a.d) + (b.h-a.h)*(b.h-a.h))
		speed := sweepSpeed
		switch {
		case a.h != b.h:
			speed = liftSpeed
		case a.h > 0:
			speed = travelSpeed
		}
		steps := int(math.Ceil(dist / speed / tick))
		for k := 0; k < steps; k++ {
			s := float64(k) / float64(steps)
			samples = append(samples, sample{
				point: point{a.u + (b.u-a.u)*s, a.d + (b.d-a.d)*s, a.h + (b.h-a.h)*s},
				down:  a.h == 0 && b.h == 0,
			})
		}
	}
	out := &pass{rows: len(ahead)}
	from := [2][]float64{restPose(left), restPose(right)}
	reached := map[int]bool{}
	for _, s := range samples {
		var joints [2][]float64
		for side := range sideNames {
			lat := s.u + half
			if side == right {
				lat = s.u - half
			}
			target := r3.Vector{X: s.d, Y: lat, Z: z + s.h}
			q, miss := r.reach(side, from[side], target)
			out.worst = math.Max(out.worst, miss)
			for j := range q {
				out.jump = math.Max(out.jump, math.Abs(q[j]-from[side][j]))
			}
			joints[side], from[side] = q, q
			if s.down {
				palm, ok := r.palm(side, q)
				if !ok {
					continue
				}
				for i, c := range balls {
					if math.Hypot(palm.X-c.X, palm.Y-c.Y) < reachedBy {
						reached[i] = true
					}
				}
			}
		}
		out.joints = append(out.joints, joints)
		out.down = append(out.down, s.down)
	}
	// The first tick's jump is from the rest pose, not between ticks.
	out.jump = 0
	for i := 1; i < len(out.joints); i++ {
		for side := range sideNames {
			for j := range out.joints[i][side] {
				out.jump = math.Max(out.jump, math.Abs(out.joints[i][side][j]-out.joints[i-1][side][j]))
			}
		}
	}
	for i := range balls {
		if reached[i] {
			out.reach = append(out.reach, i)
		}
	}
	return out, nil
}
