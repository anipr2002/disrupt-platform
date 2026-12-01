package workbench

import (
	"math"
	"math/rand/v2"

	"github.com/golang/geo/r3"
)

// The cell's dimensions, in millimetres, in the world frame: z up from the floor, x along
// the bench's long side, the bench centred on the origin. The machine's configuration
// (scripts/workbench/setup.sh) places the robot and the sensors against these: the robot
// stands at the bench's front (−y) right (+x) corner, the radar is on the front of the
// top, and the camera looks at the bench from behind the robot.
const (
	// The pedestal, on the floor.
	pedestalX, pedestalY, pedestalZ = 1000.0, 500.0, 520.0
	// The wooden top, two layers of 150 mm.
	topX, topY           = 1400.0, 850.0
	topBottom, topHeight = 520.0, 820.0
	topSeam              = 670.0
	// The insulation slab on the top.
	slabX, slabY, slabZ = 1250.0, 760.0, 120.0
	slabTop             = topHeight + slabZ
	// The balls on the slab, row 0 along its front edge and column 0 at its left end.
	ballR     = 15.0
	ballPitch = 42.0
	columns   = 28
	rows      = 17
	// The rubber mat under the bench and the robot.
	matX, matY, matZ, matCentreY = 2200.0, 1800.0, 8.0, -150.0
	// The room: walls on every side and a ceiling.
	roomXMin, roomXMax = -3000.0, 3000.0
	roomYMin, roomYMax = -3600.0, 1400.0
	roomZ              = 3000.0
	// The framed panel leaning against the back wall, left of the bench: its width
	// along x, height and thickness, and how far its foot stands from the wall.
	panelW, panelH, panelT = 1000.0, 1250.0, 60.0
	panelX                 = -1700.0
	panelFoot              = 330.0
	// The person walking the aisle, as a capsule.
	personR, personH = 250.0, 1750.0
)

// Where a knocked-off slab lands: in the aisle in front of the bench's left end, turned a
// little.
var (
	fallenSlabAt  = r3.Vector{X: -1150, Y: -1350}
	fallenSlabYaw = 15 * math.Pi / 180
)

// rgb is a colour in bytes.
type rgb struct{ R, G, B float64 }

// The world's colours, as the world store gives them.
var (
	ballRed     = rgb{232, 84, 72}
	ballGreen   = rgb{74, 200, 120}
	slabTan     = rgb{181, 146, 104}
	lightWood   = rgb{232, 218, 182}
	pedestalInk = rgb{30, 30, 32}
	matGrey     = rgb{58, 58, 62}
	panelTan    = rgb{214, 190, 150}
	personGrey  = rgb{200, 202, 206}
	cartGrey    = rgb{140, 146, 152}
	palletWood  = rgb{176, 134, 88}
)

// box is a box in the world: its centre, its axes and half its size along each.
type box struct {
	name   string
	c      r3.Vector
	ax     [3]r3.Vector
	half   r3.Vector
	colour rgb
}

// axesOf turns a box by `yaw` about z and then by `tilt` about its own x.
func axesOf(yaw, tilt float64) [3]r3.Vector {
	cy, sy := math.Cos(yaw), math.Sin(yaw)
	ct, st := math.Cos(tilt), math.Sin(tilt)
	x := r3.Vector{X: cy, Y: sy}
	y0 := r3.Vector{X: -sy, Y: cy}
	z0 := r3.Vector{Z: 1}
	return [3]r3.Vector{x, y0.Mul(ct).Add(z0.Mul(st)), y0.Mul(-st).Add(z0.Mul(ct))}
}

var upright = axesOf(0, 0)

// local is `p` in the box's own frame.
func (b box) local(p r3.Vector) r3.Vector {
	d := p.Sub(b.c)
	return r3.Vector{X: d.Dot(b.ax[0]), Y: d.Dot(b.ax[1]), Z: d.Dot(b.ax[2])}
}

// world is `l`, in the box's frame, in the world.
func (b box) world(l r3.Vector) r3.Vector {
	return b.c.Add(b.ax[0].Mul(l.X)).Add(b.ax[1].Mul(l.Y)).Add(b.ax[2].Mul(l.Z))
}

// waypoint is a place on the person's walk, on the floor.
type waypoint struct{ X, Y float64 }

// walk is the person's loop along the aisle in front of the bench, clear of the cart, the
// pallet and where a knocked-off slab lands. It passes within 1.5 m of the bench between
// the third and fifth places.
var walk = []waypoint{
	{-2600, -2000}, {-1000, -2150}, {100, -1900}, {1000, -1750},
	{2500, -2000}, {2500, -3350}, {-2600, -3350},
}

// The things standing in the aisle, for the radar and the lidar to see.
var (
	cart = box{name: "cart", c: r3.Vector{X: -1800, Y: -2750, Z: 475}, ax: upright,
		half: r3.Vector{X: 400, Y: 275, Z: 475}, colour: cartGrey}
	pallet = box{name: "pallet", c: r3.Vector{X: 1500, Y: -2650, Z: 75}, ax: upright,
		half: r3.Vector{X: 500, Y: 400, Z: 75}, colour: palletWood}
)

// person is the person walking the aisle: where their feet are, how they move, and how far
// through a stride they are.
type person struct {
	at      r3.Vector // on the floor, below their middle
	vel     r3.Vector // millimetres a second
	heading float64   // radians, anticlockwise from +x
	stride  float64   // radians through the walking cycle
	along   float64   // millimetres along the loop
}

// loopLength is the length of the person's loop.
func loopLength() float64 {
	total := 0.0
	for i := range walk {
		a, b := walk[i], walk[(i+1)%len(walk)]
		total += math.Hypot(b.X-a.X, b.Y-a.Y)
	}
	return total
}

// placeOnLoop is where `along` millimetres around the loop is, and which way it goes there.
func placeOnLoop(along float64) (r3.Vector, r3.Vector) {
	along = math.Mod(along, loopLength())
	for i := range walk {
		a, b := walk[i], walk[(i+1)%len(walk)]
		n := math.Hypot(b.X-a.X, b.Y-a.Y)
		if along <= n {
			dir := r3.Vector{X: (b.X - a.X) / n, Y: (b.Y - a.Y) / n}
			return r3.Vector{X: a.X + dir.X*along, Y: a.Y + dir.Y*along}, dir
		}
		along -= n
	}
	return r3.Vector{X: walk[0].X, Y: walk[0].Y}, r3.Vector{X: 1}
}

// step moves the person on by `dt` seconds at about a metre a second, `t` seconds since
// the world began.
func (p *person) step(t, dt float64) {
	speed := 1000 + 200*math.Sin(t/7) // mm/s
	p.along += speed * dt
	at, dir := placeOnLoop(p.along)
	p.vel = dir.Mul(speed)
	p.at = at
	// Turn towards the way they walk, not at once.
	want := math.Atan2(dir.Y, dir.X)
	turn := math.Remainder(want-p.heading, 2*math.Pi)
	p.heading += turn * math.Min(1, dt*6)
	p.stride += dt * speed / 1400 * 2 * math.Pi
}

// ball is one ball, by its place on the grid.
type ball struct {
	row, col int
	green    bool
	fallen   bool
	floor    r3.Vector // its centre on the floor, once it has fallen
}

// onSlab is where a ball's centre is on the slab, from the slab's centre top, before the
// slab is moved anywhere.
func onSlab(row, col int) r3.Vector {
	return r3.Vector{
		X: (float64(col) - float64(columns-1)/2) * ballPitch,
		Y: (float64(row) - float64(rows-1)/2) * ballPitch,
		Z: ballR,
	}
}

// edge says whether a ball is on the slab's outer row or column.
func (b ball) edge() bool {
	return b.row == 0 || b.row == rows-1 || b.col == 0 || b.col == columns-1
}

// world is everything in the cell that is not the robot.
type world struct {
	balls       []ball
	slabFallen  bool
	panelFallen bool
	fellBalls   int
	person      person
}

// newWorld is the cell as it starts: every ball red on the slab, everything standing.
func newWorld() world {
	w := world{}
	w.reset()
	return w
}

// reset puts everything back where it starts and every ball red.
func (w *world) reset() {
	w.balls = w.balls[:0]
	for r := 0; r < rows; r++ {
		for c := 0; c < columns; c++ {
			w.balls = append(w.balls, ball{row: r, col: c})
		}
	}
	w.slabFallen, w.panelFallen, w.fellBalls = false, false, 0
}

// slab is the slab, on the bench or on the floor.
func (w *world) slab() box {
	if w.slabFallen {
		return box{name: "slab", c: r3.Vector{X: fallenSlabAt.X, Y: fallenSlabAt.Y, Z: slabZ / 2},
			ax: axesOf(fallenSlabYaw, 0), half: r3.Vector{X: slabX / 2, Y: slabY / 2, Z: slabZ / 2}, colour: slabTan}
	}
	return box{name: "slab", c: r3.Vector{Z: topHeight + slabZ/2}, ax: upright,
		half: r3.Vector{X: slabX / 2, Y: slabY / 2, Z: slabZ / 2}, colour: slabTan}
}

// ballAt is where ball `i`'s centre is.
func (w *world) ballAt(i int) r3.Vector {
	b := w.balls[i]
	if b.fallen {
		return b.floor
	}
	s := w.slab()
	l := onSlab(b.row, b.col)
	l.Z += s.half.Z
	return s.world(l)
}

// panel is the framed panel: leaning against the back wall, its foot panelFoot from it,
// or flat on its face on the floor in front of where it stood. Its x is its width, y its
// thickness and z its height.
func (w *world) panel() box {
	half := r3.Vector{X: panelW / 2, Y: panelT / 2, Z: panelH / 2}
	foot := roomYMax - panelFoot
	if w.panelFallen {
		// Tipped forwards about its front foot until it lies flat.
		return box{name: "panel", c: r3.Vector{X: panelX, Y: foot - panelT - panelH/2, Z: panelT / 2},
			ax: axesOf(0, math.Pi/2), half: half, colour: panelTan}
	}
	lean := math.Asin(panelFoot / panelH)
	ax := axesOf(0, -lean)
	// Its back face's bottom edge stands on the floor at the foot; its top rests on the
	// wall.
	backFoot := r3.Vector{X: panelX, Y: foot}
	c := backFoot.Add(ax[2].Mul(panelH / 2)).Sub(ax[1].Mul(panelT / 2))
	return box{name: "panel", c: c, ax: ax, half: half, colour: panelTan}
}

// furniture is the boxes that never move: the mat, the pedestal and the top.
func furniture() []box {
	return []box{
		{name: "mat", c: r3.Vector{Y: matCentreY, Z: matZ / 2}, ax: upright,
			half: r3.Vector{X: matX / 2, Y: matY / 2, Z: matZ / 2}, colour: matGrey},
		{name: "bench-base", c: r3.Vector{Z: pedestalZ / 2}, ax: upright,
			half: r3.Vector{X: pedestalX / 2, Y: pedestalY / 2, Z: pedestalZ / 2}, colour: pedestalInk},
		{name: "bench-top", c: r3.Vector{Z: (topBottom + topHeight) / 2}, ax: upright,
			half: r3.Vector{X: topX / 2, Y: topY / 2, Z: (topHeight - topBottom) / 2}, colour: lightWood},
	}
}

// boxes is every box in the cell as it is now.
func (w *world) boxes() []box {
	return append(furniture(), w.slab(), w.panel(), cart, pallet)
}

// floorUnder is the height of what a fallen thing lands on at (x, y): the mat or the
// floor.
func floorUnder(x, y float64) float64 {
	if math.Abs(x) <= matX/2 && math.Abs(y-matCentreY) <= matY/2 {
		return matZ
	}
	return 0
}

// rollOff sends ball `i` over the nearest edge of the bench, to rest on the floor 100 to
// 300 mm beyond it.
func (w *world) rollOff(i int, rng *rand.Rand) {
	b := &w.balls[i]
	if b.fallen {
		return
	}
	at := w.ballAt(i)
	// Which edge of the top is nearest decides which way it goes.
	gaps := []struct {
		d   float64
		out r3.Vector
	}{
		{topX/2 - at.X, r3.Vector{X: 1}},
		{at.X + topX/2, r3.Vector{X: -1}},
		{topY/2 - at.Y, r3.Vector{Y: 1}},
		{at.Y + topY/2, r3.Vector{Y: -1}},
	}
	best := gaps[0]
	for _, g := range gaps[1:] {
		if g.d < best.d {
			best = g
		}
	}
	beyond := 100 + 200*rng.Float64()
	side := (rng.Float64() - 0.5) * 120
	p := at.Add(best.out.Mul(best.d + beyond))
	p = p.Add(r3.Vector{X: -best.out.Y, Y: best.out.X}.Mul(side))
	p.Z = floorUnder(p.X, p.Y) + ballR
	b.fallen, b.floor = true, p
	w.fellBalls++
}

// knockSlab puts the slab, and every ball still on it, on the floor.
func (w *world) knockSlab() {
	w.slabFallen = true
}

// personInCell says whether the person is within 1.5 m of the bench's top, seen from
// above.
func (w *world) personInCell() bool {
	dx := math.Max(0, math.Abs(w.person.at.X)-topX/2)
	dy := math.Max(0, math.Abs(w.person.at.Y)-topY/2)
	return math.Hypot(dx, dy) < 1500
}

// counts is how many balls are green, and how many are still on the grid.
func (w *world) counts() (covered, total int) {
	for _, b := range w.balls {
		if b.fallen {
			continue
		}
		total++
		if b.green {
			covered++
		}
	}
	return covered, total
}
