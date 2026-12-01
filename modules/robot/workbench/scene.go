package workbench

import (
	"math"

	"github.com/golang/geo/r3"
)

// The colours the camera sees that the world store does not give.
var (
	brick     = rgb{176, 86, 58}
	mortar    = rgb{192, 176, 158}
	wallWhite = rgb{246, 245, 241}
	skirting  = rgb{222, 220, 214}
	frameWood = rgb{196, 158, 106}
	trousers  = rgb{84, 90, 104}
	skin      = rgb{222, 188, 160}
	hair      = rgb{70, 58, 50}
	sky       = rgb{236, 236, 234}
)

// occluder is something that casts a shadow: a box, or a capsule (a sphere when its ends
// meet), with a sphere around it to rule rays out quickly.
type occluder struct {
	isBox  bool
	b      box
	a, e   r3.Vector
	r      float64
	centre r3.Vector
	bound  float64
}

func boxOccluder(b box) occluder {
	return occluder{isBox: true, b: b, centre: b.c, bound: b.half.Norm()}
}

func capsuleOccluder(a, e r3.Vector, r float64) occluder {
	return occluder{a: a, e: e, r: r, centre: a.Add(e).Mul(0.5), bound: e.Sub(a).Norm()/2 + r}
}

// blocks says whether the half-line from p along unit dir passes through the occluder.
func (o occluder) blocks(p, dir r3.Vector) bool {
	oc := o.centre.Sub(p)
	along := oc.Dot(dir)
	if along < -o.bound {
		return false
	}
	if oc.Sub(dir.Mul(along)).Norm2() > o.bound*o.bound {
		return false
	}
	if o.isBox {
		lo := o.b.local(p)
		ld := r3.Vector{X: dir.Dot(o.b.ax[0]), Y: dir.Dot(o.b.ax[1]), Z: dir.Dot(o.b.ax[2])}
		t0, t1 := 1e-3, math.Inf(1)
		for k, h := range []float64{o.b.half.X, o.b.half.Y, o.b.half.Z} {
			s := []float64{lo.X, lo.Y, lo.Z}[k]
			d := []float64{ld.X, ld.Y, ld.Z}[k]
			if math.Abs(d) < 1e-12 {
				if s < -h || s > h {
					return false
				}
				continue
			}
			ta, tb := (-h-s)/d, (h-s)/d
			if ta > tb {
				ta, tb = tb, ta
			}
			t0, t1 = math.Max(t0, ta), math.Min(t1, tb)
			if t0 > t1 {
				return false
			}
		}
		return true
	}
	return rayToSegment(p, dir, o.a, o.e) < o.r
}

// rayToSegment is the least distance between the half-line from p along unit dir and the
// segment from a to b.
func rayToSegment(p, dir, a, b r3.Vector) float64 {
	u := b.Sub(a)
	w := p.Sub(a)
	uu, ud, dd := u.Dot(u), u.Dot(dir), dir.Dot(dir)
	uw, dw := u.Dot(w), dir.Dot(w)
	den := uu*dd - ud*ud
	var s, t float64 // s along the segment, t along the ray
	if den < 1e-9 {
		s, t = 0, -dw/dd
	} else {
		s = (dd*uw - ud*dw) / den
		t = (ud*uw - uu*dw) / den
	}
	if t < 0 {
		t = 0
		s = uw / uu
	}
	s = math.Max(0, math.Min(1, s))
	// With s clamped, the nearest point of the ray to it.
	t = math.Max(0, a.Add(u.Mul(s)).Sub(p).Dot(dir)/dd)
	return a.Add(u.Mul(s)).Sub(p.Add(dir.Mul(t))).Norm()
}

// cell is what the camera draws: the world, the robot's limbs and the person's. What never
// moves (the room, the furniture, the slab and the panel) casts the still shadows; the
// robot and the person cast the moving ones.
type cell struct {
	v      view
	slab   box
	panel  box
	onSlab [rows][columns]bool
	limbs  []limb
	person []limb
	still  shadows
	moving shadows
}

// Shadows are found through a grid of the room for each 100 mm of height, listing in each
// square the occluders whose shadow may fall there, so each point tests only those.
const (
	shadowLevels = 14 // up to 1.4 m: nothing higher takes a shadow
	shadowLevel  = 100.0
	shadowSquare = 100.0
	shadowXs     = int((roomXMax - roomXMin) / shadowSquare)
	shadowYs     = int((roomYMax - roomYMin) / shadowSquare)
)

// shadows is a set of occluders, and for each level and square of the room, the indices of
// those whose shadow may fall there.
type shadows struct {
	occluders []occluder
	grid      [shadowLevels][][]int
}

func newShadows(occluders []occluder) shadows {
	s := shadows{occluders: occluders}
	slope := math.Hypot(sun.X, sun.Y) / sun.Z
	for level := range s.grid {
		grid := make([][]int, shadowXs*shadowYs)
		z := (float64(level) + 0.5) * shadowLevel
		for i, o := range occluders {
			if o.centre.Z+o.bound < z-shadowLevel/2 {
				continue
			}
			rise := math.Max(0, o.centre.Z-z)
			at := o.centre.Sub(sun.Mul(rise / sun.Z))
			reach := o.bound*(1+slope) + shadowLevel/2*slope + shadowSquare
			x0 := max(0, int((at.X-reach-roomXMin)/shadowSquare))
			x1 := min(shadowXs-1, int((at.X+reach-roomXMin)/shadowSquare))
			y0 := max(0, int((at.Y-reach-roomYMin)/shadowSquare))
			y1 := min(shadowYs-1, int((at.Y+reach-roomYMin)/shadowSquare))
			for y := y0; y <= y1; y++ {
				for x := x0; x <= x1; x++ {
					grid[y*shadowXs+x] = append(grid[y*shadowXs+x], i)
				}
			}
		}
		s.grid[level] = grid
	}
	return s
}

// lightAt is how much sunlight reaches p past these occluders: 1 in the open, less in
// shadow.
func (s *shadows) lightAt(p r3.Vector) float64 {
	level := int(p.Z / shadowLevel)
	x := int((p.X - roomXMin) / shadowSquare)
	y := int((p.Y - roomYMin) / shadowSquare)
	if p.Z < 0 || level >= shadowLevels || p.X < roomXMin || x >= shadowXs || p.Y < roomYMin || y >= shadowYs {
		return 1
	}
	square := s.grid[level][y*shadowXs+x]
	if len(square) == 0 {
		return 1
	}
	q := p.Add(sun.Mul(0.5))
	for _, i := range square {
		if s.occluders[i].blocks(q, sun) {
			return shadowed
		}
	}
	return 1
}

// stillKey names what the still part of the picture depends on: what has fallen.
func stillKey(w *world) string {
	key := make([]byte, 0, 2+len(w.balls))
	for _, on := range []bool{w.slabFallen, w.panelFallen} {
		key = append(key, map[bool]byte{false: '0', true: '1'}[on])
	}
	for _, b := range w.balls {
		key = append(key, map[bool]byte{false: '0', true: '1'}[b.fallen])
	}
	return string(key)
}

func newCell(v view) *cell {
	c := &cell{v: v, slab: v.w.slab(), panel: v.w.panel()}
	for _, b := range v.w.balls {
		if !b.fallen {
			c.onSlab[b.row][b.col] = true
		}
	}
	c.limbs = v.robot.limbs(v.joints)
	if v.robotDown {
		c.limbs = fallen(v.robot, c.limbs)
	}
	c.person = personLimbs(v.w.person)
	var still, moving []occluder
	for _, b := range append(furniture()[1:], c.slab, c.panel, cart, pallet) {
		still = append(still, boxOccluder(b))
	}
	for _, l := range append(append([]limb(nil), c.limbs...), c.person...) {
		switch l.kind {
		case capsuleLimb:
			moving = append(moving, capsuleOccluder(l.a, l.b, l.r))
		case sphereLimb:
			moving = append(moving, capsuleOccluder(l.a, l.a, l.r))
		default:
			moving = append(moving, boxOccluder(l.box))
		}
	}
	c.still, c.moving = newShadows(still), newShadows(moving)
	return c
}

// fallen tips the robot over backwards about its heels, as a G1 drops when its motors
// let go, and lays it on the floor.
func fallen(r *robot, limbs []limb) []limb {
	pelvis := r.place.Point()
	rot := r.place.Orientation().RotationMatrix()
	forward, side := rot.Col(0), rot.Col(1)
	pivot := r3.Vector{X: pelvis.X, Y: pelvis.Y}.Sub(forward.Mul(120))
	angle := -85 * math.Pi / 180
	turn := func(p r3.Vector) r3.Vector {
		v := p.Sub(pivot)
		k := side
		v = v.Mul(math.Cos(angle)).Add(k.Cross(v).Mul(math.Sin(angle))).Add(k.Mul(k.Dot(v) * (1 - math.Cos(angle))))
		return pivot.Add(v)
	}
	out := make([]limb, len(limbs))
	lowest := math.Inf(1)
	for i, l := range limbs {
		l.a, l.b = turn(l.a), turn(l.b)
		if l.kind == boxLimb {
			l.box.c = turn(l.box.c)
			for k := range l.box.ax {
				l.box.ax[k] = turn(pivot.Add(l.box.ax[k])).Sub(pivot)
			}
			lowest = math.Min(lowest, l.box.c.Z-l.box.half.Norm()*0.6)
		} else {
			lowest = math.Min(lowest, math.Min(l.a.Z, l.b.Z)-l.r)
		}
		out[i] = l
	}
	lift := r3.Vector{Z: matZ - lowest}
	for i := range out {
		out[i].a, out[i].b = out[i].a.Add(lift), out[i].b.Add(lift)
		out[i].box.c = out[i].box.c.Add(lift)
	}
	return out
}

// personLimbs is the walking person as capsules and spheres, mid-stride.
func personLimbs(p person) []limb {
	f := r3.Vector{X: math.Cos(p.heading), Y: math.Sin(p.heading)}
	s := r3.Vector{X: -f.Y, Y: f.X}
	at := func(fw, sd, z float64) r3.Vector {
		return p.at.Add(f.Mul(fw)).Add(s.Mul(sd)).Add(r3.Vector{Z: z})
	}
	swing := math.Sin(p.stride)
	var out []limb
	for _, side := range []float64{-1, 1} {
		out = append(out,
			limb{kind: capsuleLimb, a: at(0, side*95, 880), b: at(side*swing*230, side*105, 70), r: 68, colour: trousers},
			limb{kind: capsuleLimb, a: at(0, side*215, 1400), b: at(-side*swing*170, side*245, 830), r: 50, colour: personGrey})
	}
	out = append(out,
		limb{kind: capsuleLimb, a: at(0, 0, 980), b: at(0, 0, 1390), r: 175, colour: personGrey},
		limb{kind: sphereLimb, a: at(0, 0, 1630), r: 105, colour: skin},
		limb{kind: sphereLimb, a: at(-25, 0, 1665), r: 100, colour: hair})
	return out
}

// ballShadow is how much light reaches a point on the slab's top past the balls on it.
func (c *cell) ballShadow(p r3.Vector) float64 {
	l := c.slab.local(p)
	// Where the ray to the sun is as high as the balls' centres.
	lift := ballR / sun.Z
	ld := r3.Vector{X: sun.Dot(c.slab.ax[0]), Y: sun.Dot(c.slab.ax[1])}
	cx := (l.X+ld.X*lift)/ballPitch + float64(columns-1)/2
	cy := (l.Y+ld.Y*lift)/ballPitch + float64(rows-1)/2
	col, row := int(math.Round(cx)), int(math.Round(cy))
	for r := row - 1; r <= row+1; r++ {
		for k := col - 1; k <= col+1; k++ {
			if r < 0 || r >= rows || k < 0 || k >= columns || !c.onSlab[r][k] {
				continue
			}
			centre := onSlab(r, k)
			// The ray from the slab's top, in the slab's frame, to the ball.
			o := r3.Vector{X: l.X, Y: l.Y, Z: 0}
			d := r3.Vector{X: ld.X, Y: ld.Y, Z: sun.Dot(c.slab.ax[2])}
			oc := centre.Sub(o)
			t := oc.Dot(d)
			if t > 0 && oc.Sub(d.Mul(t)).Norm2() < ballR*ballR {
				return 0.6
			}
			// The ring where a ball sits on the slab is darker still.
			if dist := math.Hypot(l.X-centre.X, l.Y-centre.Y); dist < ballR*0.75 {
				return 0.5
			}
		}
	}
	return 1
}

func (c *cell) floor(p r3.Vector) rgb {
	const long, high, gap = 240.0, 115.0, 9.0
	row := math.Floor(p.Y / high)
	shift := 0.0
	if int(row)%2 != 0 {
		shift = long / 2
	}
	col := math.Floor((p.X + shift) / long)
	lx, ly := p.X+shift-col*long, p.Y-row*high
	var base rgb
	if lx < gap || ly < gap {
		base = scale(mortar, 0.94+0.1*hash(int(p.X/4), int(p.Y/4)))
	} else {
		k := 0.82 + 0.3*hash(int(col), int(row))
		base = scale(brick, k*(0.95+0.1*noise(p.X/12, p.Y/12)))
	}
	return base
}

func (c *cell) mat(p, n r3.Vector) rgb {
	h := hash(int(math.Floor(p.X/5)), int(math.Floor(p.Y/5)))
	base := matGrey
	switch {
	case h > 0.93:
		base = rgb{128, 128, 134}
	case h > 0.86:
		base = rgb{92, 92, 98}
	case h < 0.06:
		base = rgb{36, 36, 40}
	}
	if n.Z < 0.5 {
		return scale(matGrey, 0.8)
	}
	return base
}

func wall(p r3.Vector) rgb {
	if p.Z < 90 {
		return skirting
	}
	return scale(wallWhite, 1-0.06*math.Exp(-p.Z/400))
}

func pedestal(p, n r3.Vector) rgb {
	return scale(pedestalInk, 0.95+0.1*noise(p.X/30, p.Z/30))
}

func (c *cell) top(p, n r3.Vector) rgb {
	// Grain along the boards' length, wandering a little.
	grain := 0.955 + 0.03*math.Sin(p.Y/4.5+3*noise(p.X/220, p.Y/35)) + 0.03*noise(p.X/9, p.Y/1.5)
	base := scale(lightWood, grain)
	if n.Z > 0.5 {
		return base
	}
	// The two layers, and the plies in each.
	if math.Abs(p.Z-topSeam) < 2 {
		return rgb{150, 132, 100}
	}
	if math.Mod(p.Z-topBottom, 18.75) < 1.2 {
		return scale(base, 0.9)
	}
	return base
}

// fibre is the look of the mineral wool: short fibres along the slab's length, and specks.
func fibre(base rgb, a, b float64) rgb {
	f := 0.55*noise(a/2.2, b/10) + 0.3*noise(a/7, b/25) + 0.15*noise(a/1.1, b/1.1)
	k := 0.8 + 0.38*f
	if hash(int(math.Floor(a/3)), int(math.Floor(b/3))) < 0.025 {
		k *= 0.72
	}
	return scale(base, k)
}

func (c *cell) slabColour(p, n r3.Vector) rgb {
	l := c.slab.local(p)
	if n.Dot(c.slab.ax[2]) > 0.5 {
		return scale(fibre(slabTan, l.X, l.Y), c.ballShadow(p))
	}
	// The sides show the slab's layers.
	along := l.X
	if math.Abs(n.Dot(c.slab.ax[0])) > 0.5 {
		along = l.Y
	}
	return fibre(scale(slabTan, 0.95), along, l.Z*4)
}

func (c *cell) panelColour(p, n r3.Vector) rgb {
	l := c.panel.local(p)
	front := n.Dot(c.panel.ax[1]) < -0.5
	const border = 70.0
	inside := math.Abs(l.X) < panelW/2-border && math.Abs(l.Z) < panelH/2-border
	if front && inside {
		return fibre(panelTan, l.X, l.Z)
	}
	grain := 0.93 + 0.07*math.Sin((l.X+l.Z)/6+5*noise(l.X/80, l.Z/300))
	return scale(frameWood, grain)
}

func palletColour(p, n r3.Vector) rgb {
	if n.Z > 0.5 && math.Mod(p.X+5000, 140) < 30 {
		return rgb{60, 46, 32} // the gaps between the slats
	}
	return scale(palletWood, 0.92+0.08*noise(p.X/40, p.Y/200))
}

// drawStill draws what never moves: the room, the furniture, the slab and the panel,
// with their own shadows.
func (c *cell) drawStill(cv *canvas) {
	cv.light = c.still.lightAt
	cv.drawFace(face{pts: []r3.Vector{
		{X: roomXMin, Y: roomYMin}, {X: roomXMax, Y: roomYMin}, {X: roomXMax, Y: roomYMax}, {X: roomXMin, Y: roomYMax},
	}, n: r3.Vector{Z: 1}, albedo: c.floor, receives: true})
	walls := []struct {
		a, b r3.Vector
		n    r3.Vector
	}{
		{r3.Vector{X: roomXMin, Y: roomYMax}, r3.Vector{X: roomXMax, Y: roomYMax}, r3.Vector{Y: -1}},
		{r3.Vector{X: roomXMax, Y: roomYMax}, r3.Vector{X: roomXMax, Y: roomYMin}, r3.Vector{X: -1}},
		{r3.Vector{X: roomXMax, Y: roomYMin}, r3.Vector{X: roomXMin, Y: roomYMin}, r3.Vector{Y: 1}},
		{r3.Vector{X: roomXMin, Y: roomYMin}, r3.Vector{X: roomXMin, Y: roomYMax}, r3.Vector{X: 1}},
	}
	for _, w := range walls {
		top := r3.Vector{Z: roomZ}
		cv.drawFace(face{pts: []r3.Vector{w.a, w.b, w.b.Add(top), w.a.Add(top)}, n: w.n, albedo: wall, gain: 1.22})
	}
	parts := furniture()
	cv.drawBox(parts[0], c.mat, 1, true)
	cv.drawBox(parts[1], pedestal, 1, false)
	cv.drawBox(parts[2], c.top, 1, true)
	cv.drawBox(c.slab, c.slabColour, 1, true)
	cv.drawBox(c.panel, c.panelColour, 1, false)
	cv.drawBox(cart, func(p, n r3.Vector) rgb { return cartGrey }, 1, false)
	cv.drawBox(pallet, palletColour, 1, true)
	cv.light = nil
}

// shadeMoving darkens what the robot and the person shade, of the still part already
// drawn, in the canvas's rows.
func (c *cell) shadeMoving(cv *canvas, still *canvas) {
	for y := cv.y0; y <= cv.y1; y++ {
		for x := 0; x < cv.w; x++ {
			i := y*cv.w + x
			if still.shade[i] != 1 {
				continue
			}
			p := r3.Vector{X: float64(still.world[3*i]), Y: float64(still.world[3*i+1]), Z: float64(still.world[3*i+2])}
			if c.moving.lightAt(p) < 1 {
				cv.colour[3*i] *= shadowed
				cv.colour[3*i+1] *= shadowed
				cv.colour[3*i+2] *= shadowed
			}
		}
	}
}

// drawMoving draws what moves or changes colour: the balls, the robot and the person.
func (c *cell) drawMoving(cv *canvas) {
	for i, b := range c.v.w.balls {
		colour := ballRed
		if b.green {
			colour = ballGreen
		}
		cv.drawSphere(c.v.w.ballAt(i), ballR, colour, 0.35)
	}
	for _, l := range append(append([]limb(nil), c.limbs...), c.person...) {
		switch l.kind {
		case capsuleLimb:
			cv.drawCapsule(l.a, l.b, l.r, l.colour)
		case sphereLimb:
			cv.drawSphere(l.a, l.r, l.colour, 0.12)
		default:
			colour := l.colour
			cv.drawBox(l.box, func(p, n r3.Vector) rgb { return colour }, 1, false)
		}
	}
}
