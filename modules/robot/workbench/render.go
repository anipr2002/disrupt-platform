package workbench

import (
	"image"
	"image/color"
	"math"

	"github.com/golang/geo/r3"
)

// The renderer draws the cell through a pinhole, as viam-server's cameras see: +z along
// the optical axis, +x right, +y down, a point at (x, y, z) in the camera's frame landing
// on pixel (fx·x/z + ppx, fy·y/z + ppy), pixel centres at whole numbers. Flat faces are
// rasterised with a depth buffer; balls, limbs and the person are found exactly, ray by
// ray, within their outlines. Every pixel is the mean of supersample × supersample rays.

// lens is a pinhole camera's intrinsics.
type lens struct {
	w, h           int
	fx, fy, cx, cy float64
}

// eye is where a camera is: its place and its axes in the world.
type eye struct {
	o       r3.Vector
	x, y, z r3.Vector
}

func (e eye) see(p r3.Vector) r3.Vector {
	d := p.Sub(e.o)
	return r3.Vector{X: d.Dot(e.x), Y: d.Dot(e.y), Z: d.Dot(e.z)}
}

const (
	supersample = 2
	near        = 50.0 // millimetres: nothing nearer the camera is drawn
)

// sun is the way the light comes from: above the bench's front left, so the back wall
// the camera sees is lit and shadows fall behind and to the right.
var sun = r3.Vector{X: -0.4, Y: -0.45, Z: 1}.Normalize()

// canvas is a picture being drawn, at supersample times the size. A canvas draws only
// the rows from y0 to y1, so several can draw one picture at once, a band each.
//
// A canvas drawing what never moves also keeps, for each sub-pixel, the world point it
// shows and how much sunlight reaches it there (world and shade), or -1 for a point that
// takes no shadow; light says how much reaches a point, for faces that take shadows.
type canvas struct {
	l      lens
	e      eye
	w, h   int
	y0, y1 int
	colour []float32
	depth  []float32
	world  []float32
	shade  []float32
	light  func(p r3.Vector) float64
}

func newCanvas(l lens, e eye, sky rgb) *canvas {
	w, h := l.w*supersample, l.h*supersample
	c := &canvas{l: l, e: e, w: w, h: h, y0: 0, y1: h - 1,
		colour: make([]float32, 3*w*h), depth: make([]float32, w*h)}
	for i := range c.depth {
		c.depth[i] = float32(math.Inf(1))
		c.colour[3*i], c.colour[3*i+1], c.colour[3*i+2] = float32(sky.R), float32(sky.G), float32(sky.B)
	}
	return c
}

// ray is the direction, in the camera's frame and not of unit length, through the centre
// of sub-pixel (i, j).
func (c *canvas) ray(i, j int) r3.Vector {
	u := (float64(i)+0.5)/supersample - 0.5
	v := (float64(j)+0.5)/supersample - 0.5
	return r3.Vector{X: (u - c.l.cx) / c.l.fx, Y: (v - c.l.cy) / c.l.fy, Z: 1}
}

// screen is where a point in the camera's frame lands, in sub-pixels whose centres are at
// whole numbers.
func (c *canvas) screen(p r3.Vector) (float64, float64) {
	u := c.l.fx*p.X/p.Z + c.l.cx
	v := c.l.fy*p.Y/p.Z + c.l.cy
	return (u+0.5)*supersample - 0.5, (v+0.5)*supersample - 0.5
}

// lit is a colour under the sun on a surface facing `n`, brightened by `gain`.
func lit(albedo rgb, n r3.Vector, gain float64) rgb {
	light := (0.6 + 0.45*math.Max(0, n.Dot(sun))) * gain
	return rgb{albedo.R * light, albedo.G * light, albedo.B * light}
}

// shine adds a highlight seen from the camera, for glossy things.
func shine(c rgb, n, toEye r3.Vector, strength, power float64) rgb {
	h := sun.Add(toEye).Normalize()
	s := strength * math.Pow(math.Max(0, n.Dot(h)), power) * 255
	return rgb{c.R + s, c.G + s, c.B + s}
}

// shadowed is how much sunlight reaches a point in shadow: the rest is the sky's.
const shadowed = 0.62

func (c *canvas) put(i int, z float64, col rgb) {
	c.depth[i] = float32(z)
	c.colour[3*i] = float32(col.R)
	c.colour[3*i+1] = float32(col.G)
	c.colour[3*i+2] = float32(col.B)
}

// face is a flat convex polygon in the world, its outward normal, a colour for each point
// on it, and how bright it is lit.
type face struct {
	pts      []r3.Vector
	n        r3.Vector
	albedo   func(p r3.Vector) rgb
	gain     float64
	receives bool // shadows fall on it
}

// drawFace rasterises a face, its points' colours worked out where each sub-pixel sees it.
func (c *canvas) drawFace(f face) {
	if f.gain == 0 {
		f.gain = 1
	}
	// Faces turned away are not seen.
	if f.n.Dot(f.pts[0].Sub(c.e.o)) >= 0 {
		return
	}
	// Clip against the near plane, in the camera's frame, keeping each point's world
	// place.
	type vert struct{ cam, world r3.Vector }
	in := make([]vert, len(f.pts))
	for i, p := range f.pts {
		in[i] = vert{c.e.see(p), p}
	}
	var out []vert
	for i := range in {
		a, b := in[i], in[(i+1)%len(in)]
		ain, bin := a.cam.Z >= near, b.cam.Z >= near
		if ain {
			out = append(out, a)
		}
		if ain != bin {
			t := (near - a.cam.Z) / (b.cam.Z - a.cam.Z)
			out = append(out, vert{a.cam.Add(b.cam.Sub(a.cam).Mul(t)), a.world.Add(b.world.Sub(a.world).Mul(t))})
		}
	}
	if len(out) < 3 {
		return
	}
	type sv struct {
		x, y, iz float64
		pw       r3.Vector // world place over depth
	}
	s := make([]sv, len(out))
	for i, v := range out {
		x, y := c.screen(v.cam)
		iz := 1 / v.cam.Z
		s[i] = sv{x, y, iz, v.world.Mul(iz)}
	}
	n := f.n
	for k := 1; k+1 < len(s); k++ {
		a, b, d := s[0], s[k], s[k+1]
		area := (b.x-a.x)*(d.y-a.y) - (b.y-a.y)*(d.x-a.x)
		if math.Abs(area) < 1e-9 {
			continue
		}
		minX := int(math.Max(0, math.Floor(math.Min(a.x, math.Min(b.x, d.x)))))
		maxX := int(math.Min(float64(c.w-1), math.Ceil(math.Max(a.x, math.Max(b.x, d.x)))))
		minY := int(math.Max(float64(c.y0), math.Floor(math.Min(a.y, math.Min(b.y, d.y)))))
		maxY := int(math.Min(float64(c.y1), math.Ceil(math.Max(a.y, math.Max(b.y, d.y)))))
		for y := minY; y <= maxY; y++ {
			py := float64(y)
			for x := minX; x <= maxX; x++ {
				px := float64(x)
				w0 := ((b.x-px)*(d.y-py) - (b.y-py)*(d.x-px)) / area
				w1 := ((d.x-px)*(a.y-py) - (d.y-py)*(a.x-px)) / area
				w2 := 1 - w0 - w1
				if w0 < 0 || w1 < 0 || w2 < 0 {
					continue
				}
				iz := w0*a.iz + w1*b.iz + w2*d.iz
				z := 1 / iz
				i := y*c.w + x
				if z >= float64(c.depth[i]) {
					continue
				}
				p := a.pw.Mul(w0).Add(b.pw.Mul(w1)).Add(d.pw.Mul(w2)).Mul(z)
				k := -1.0
				if f.receives && c.light != nil {
					k = c.light(p)
				}
				col := lit(f.albedo(p), n, f.gain)
				if k >= 0 {
					col = scale(col, k)
				}
				c.put(i, z, col)
				if c.world != nil {
					c.world[3*i], c.world[3*i+1], c.world[3*i+2] = float32(p.X), float32(p.Y), float32(p.Z)
					c.shade[i] = float32(k)
				}
			}
		}
	}
}

// drawBox draws a box's faces, each coloured by `albedo`, which is given the point and
// the face's normal. Shadows fall on its upward face when it `receives` them.
func (c *canvas) drawBox(b box, albedo func(p, n r3.Vector) rgb, gain float64, receives bool) {
	for axis := 0; axis < 3; axis++ {
		for _, sign := range []float64{-1, 1} {
			n := b.ax[axis].Mul(sign)
			u, v := b.ax[(axis+1)%3], b.ax[(axis+2)%3]
			hu, hv := []float64{b.half.X, b.half.Y, b.half.Z}[(axis+1)%3], []float64{b.half.X, b.half.Y, b.half.Z}[(axis+2)%3]
			ha := []float64{b.half.X, b.half.Y, b.half.Z}[axis]
			centre := b.c.Add(n.Mul(ha))
			pts := []r3.Vector{
				centre.Add(u.Mul(-hu)).Add(v.Mul(-hv)),
				centre.Add(u.Mul(hu)).Add(v.Mul(-hv)),
				centre.Add(u.Mul(hu)).Add(v.Mul(hv)),
				centre.Add(u.Mul(-hu)).Add(v.Mul(hv)),
			}
			nn := n
			c.drawFace(face{pts: pts, n: nn, albedo: func(p r3.Vector) rgb { return albedo(p, nn) }, gain: gain,
				receives: receives && nn.Z > 0.5})
		}
	}
}

// outline is the sub-pixels a sphere of radius r about centre p (camera frame) may cover.
func (c *canvas) outline(p r3.Vector, r float64) (x0, y0, x1, y1 int, ok bool) {
	if p.Z-r < near {
		return 0, 0, 0, 0, false
	}
	x, y := c.screen(p)
	// A sphere's outline is an ellipse no wider than this, seen from any angle within
	// the picture.
	d := math.Sqrt(math.Max(p.Z*p.Z-r*r, 1))
	k := r / d * supersample * 1.6
	rx, ry := k*c.l.fx*math.Max(1, math.Hypot(p.X, p.Z)/p.Z), k*c.l.fy*math.Max(1, math.Hypot(p.Y, p.Z)/p.Z)
	x0, x1 = int(math.Floor(x-rx)), int(math.Ceil(x+rx))
	y0, y1 = int(math.Floor(y-ry)), int(math.Ceil(y+ry))
	if x1 < 0 || y1 < c.y0 || x0 >= c.w || y0 > c.y1 {
		return 0, 0, 0, 0, false
	}
	return max(0, x0), max(c.y0, y0), min(c.w-1, x1), min(c.y1, y1), true
}

// drawSphere draws a sphere at `centre` in the world.
func (c *canvas) drawSphere(centre r3.Vector, r float64, albedo rgb, gloss float64) {
	p := c.e.see(centre)
	x0, y0, x1, y1, ok := c.outline(p, r)
	if !ok {
		return
	}
	cc := p.Dot(p) - r*r
	for y := y0; y <= y1; y++ {
		for x := x0; x <= x1; x++ {
			d := c.ray(x, y)
			a := d.Dot(d)
			b := d.Dot(p)
			disc := b*b - a*cc
			if disc < 0 {
				continue
			}
			t := (b - math.Sqrt(disc)) / a
			z := t // the ray's z is 1 per unit of t
			i := y*c.w + x
			if t <= 0 || z >= float64(c.depth[i]) {
				continue
			}
			hit := d.Mul(t)
			nCam := hit.Sub(p).Mul(1 / r)
			n := c.e.x.Mul(nCam.X).Add(c.e.y.Mul(nCam.Y)).Add(c.e.z.Mul(nCam.Z))
			toEye := c.e.x.Mul(-d.X).Add(c.e.y.Mul(-d.Y)).Add(c.e.z.Mul(-d.Z)).Normalize()
			col := lit(albedo, n, 1)
			if gloss > 0 {
				col = shine(col, n, toEye, gloss, 40)
			}
			c.put(i, z, col)
		}
	}
}

// drawCapsule draws a capsule from a to b in the world, of radius r.
func (c *canvas) drawCapsule(a, b r3.Vector, r float64, albedo rgb) {
	pa, pb := c.e.see(a), c.e.see(b)
	ax0, ay0, ax1, ay1, okA := c.outline(pa, r)
	bx0, by0, bx1, by1, okB := c.outline(pb, r)
	if !okA || !okB {
		return
	}
	x0, y0, x1, y1 := min(ax0, bx0), min(ay0, by0), max(ax1, bx1), max(ay1, by1)
	ba := pb.Sub(pa)
	baba := ba.Dot(ba)
	if baba < 1e-9 {
		c.drawSphere(a, r, albedo, 0.1)
		return
	}
	oa := pa.Mul(-1) // the ray starts at the camera
	baoa := ba.Dot(oa)
	oaoa := oa.Dot(oa)
	for y := y0; y <= y1; y++ {
		for x := x0; x <= x1; x++ {
			d := c.ray(x, y)
			rd := d.Normalize()
			bard := ba.Dot(rd)
			rdoa := rd.Dot(oa)
			qa := baba - bard*bard
			qb := baba*rdoa - baoa*bard
			qc := baba*oaoa - baoa*baoa - r*r*baba
			h := qb*qb - qa*qc
			if h < 0 {
				continue
			}
			// The side first (Íñigo Quílez's capsule intersection), then whichever end the
			// ray meets the side's line beyond.
			t := (-qb - math.Sqrt(h)) / math.Max(qa, 1e-12)
			along := baoa + t*bard
			if along <= 0 || along >= baba {
				oc := oa
				if along > 0 {
					oc = pb.Mul(-1)
				}
				b2 := rd.Dot(oc)
				c2 := oc.Dot(oc) - r*r
				h2 := b2*b2 - c2
				if h2 <= 0 {
					continue
				}
				t = -b2 - math.Sqrt(h2)
			}
			if t <= 0 {
				continue
			}
			hit := rd.Mul(t)
			z := hit.Z
			i := y*c.w + x
			if z >= float64(c.depth[i]) {
				continue
			}
			k := math.Max(0, math.Min(1, hit.Sub(pa).Dot(ba)/baba))
			nCam := hit.Sub(pa.Add(ba.Mul(k))).Mul(1 / r)
			n := c.e.x.Mul(nCam.X).Add(c.e.y.Mul(nCam.Y)).Add(c.e.z.Mul(nCam.Z))
			toEye := c.e.x.Mul(-rd.X).Add(c.e.y.Mul(-rd.Y)).Add(c.e.z.Mul(-rd.Z))
			c.put(i, z, shine(lit(albedo, n, 1), n, toEye, 0.12, 20))
		}
	}
}

// image averages the sub-pixels into the picture.
func (c *canvas) image() *image.RGBA {
	img := image.NewRGBA(image.Rect(0, 0, c.l.w, c.l.h))
	for y := 0; y < c.l.h; y++ {
		for x := 0; x < c.l.w; x++ {
			var sum [3]float32
			for dy := 0; dy < supersample; dy++ {
				for dx := 0; dx < supersample; dx++ {
					i := 3 * ((y*supersample+dy)*c.w + x*supersample + dx)
					sum[0] += c.colour[i]
					sum[1] += c.colour[i+1]
					sum[2] += c.colour[i+2]
				}
			}
			n := float32(supersample * supersample)
			img.SetRGBA(x, y, color.RGBA{byteOf(sum[0] / n), byteOf(sum[1] / n), byteOf(sum[2] / n), 255})
		}
	}
	return img
}

func byteOf(v float32) uint8 {
	return uint8(math.Round(math.Max(0, math.Min(255, float64(v)))))
}

// hash is a number from 0 to 1 that looks random for each pair of whole numbers.
func hash(x, y int) float64 {
	h := uint32(x)*374761393 + uint32(y)*668265263
	h = (h ^ (h >> 13)) * 1274126177
	h ^= h >> 16
	return float64(h&0xffffff) / float64(0xffffff)
}

// noise is smooth value noise: about 0 to 1, changing over a unit of x and y.
func noise(x, y float64) float64 {
	x0, y0 := math.Floor(x), math.Floor(y)
	fx, fy := x-x0, y-y0
	ix, iy := int(x0), int(y0)
	sx, sy := fx*fx*(3-2*fx), fy*fy*(3-2*fy)
	a := hash(ix, iy) + (hash(ix+1, iy)-hash(ix, iy))*sx
	b := hash(ix, iy+1) + (hash(ix+1, iy+1)-hash(ix, iy+1))*sx
	return a + (b-a)*sy
}

func scale(c rgb, k float64) rgb { return rgb{c.R * k, c.G * k, c.B * k} }

func mix(a, b rgb, t float64) rgb {
	return rgb{a.R + (b.R-a.R)*t, a.G + (b.G-a.G)*t, a.B + (b.B-a.B)*t}
}
