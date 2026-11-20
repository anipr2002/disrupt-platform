package boardcamera

import (
	"image"
	"math"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/spatialmath"
)

// Grey levels: ink, paper and what is behind the board. The same as the pictures
// Disrupt's calibration crate draws in its tests (crates/calibration/src/synthetic.rs).
const (
	dark       = 30.0
	paper      = 225.0
	background = 90.0
)

// rays is how many rays a pixel averages, and step how far each steps the row: two
// Fibonacci numbers, which spread the rays evenly in every direction, each in a column
// and a row of its own. Averaged, they blur each edge by its area as a sensor does, so
// corners can be found to a fraction of a pixel; a regular grid of nine places an edge
// square to the picture only to a third of a pixel. Disrupt's calibration tests draw
// their pictures the same way (crates/calibration/src/synthetic.rs).
const (
	rays = 13
	step = 8
)

// Lens is the true lens: focal lengths and principal point in pixels, and
// Brown–Conrady distortion as viam-server's configuration writes it.
type Lens struct {
	Fx  float64 `json:"fx"`
	Fy  float64 `json:"fy"`
	Ppx float64 `json:"ppx"`
	Ppy float64 `json:"ppy"`
	Rk1 float64 `json:"rk1"`
	Rk2 float64 `json:"rk2"`
	Rk3 float64 `json:"rk3"`
	Tp1 float64 `json:"tp1"`
	Tp2 float64 `json:"tp2"`
}

// Board is the checkerboard: inner corners each way, and the side of a square in
// millimetres. Its frame has its origin at the inner corner beside a dark corner
// square, x along the columns, y along the rows, z out of the printed face.
type Board struct {
	Columns  int     `json:"columns"`
	Rows     int     `json:"rows"`
	SquareMM float64 `json:"square_mm"`
}

// Distort bends a point on the plane a millimetre in front of the camera as the lens
// does, by viam-server's own formula (rimage/transform.BrownConrady.Transform).
func (l Lens) Distort(x, y float64) (float64, float64) {
	r2 := x*x + y*y
	radial := 1 + r2*(l.Rk1+r2*(l.Rk2+r2*l.Rk3))
	return x*radial + 2*l.Tp1*x*y + l.Tp2*(r2+2*x*x),
		y*radial + 2*l.Tp2*x*y + l.Tp1*(r2+2*y*y)
}

// undistort inverts Distort by iterating, as OpenCV's undistortPoints does.
func (l Lens) undistort(xd, yd float64) (float64, float64) {
	x, y := xd, yd
	for i := 0; i < 30; i++ {
		r2 := x*x + y*y
		radial := 1 + r2*(l.Rk1+r2*(l.Rk2+r2*l.Rk3))
		dx := 2*l.Tp1*x*y + l.Tp2*(r2+2*x*x)
		dy := l.Tp1*(r2+2*y*y) + 2*l.Tp2*x*y
		x = (xd - dx) / radial
		y = (yd - dy) / radial
	}
	return x, y
}

// Project puts a point in the camera's frame (x right, y down, z out along the axis,
// in millimetres) in the picture, in pixels with their centres at whole numbers; ok
// is false for a point at or behind the camera.
func (l Lens) Project(p r3.Vector) (u, v float64, ok bool) {
	if p.Z <= 0 {
		return 0, 0, false
	}
	x, y := l.Distort(p.X/p.Z, p.Y/p.Z)
	return l.Fx*x + l.Ppx, l.Fy*y + l.Ppy, true
}

// Rays is the direction every sample of every pixel looks along, worked out once for a
// lens and a size, as two float32s a sample.
type Rays struct {
	width, height int
	xy            []float32
}

// NewRays traces each sample of a width × height picture back through the lens.
func NewRays(l Lens, width, height int) *Rays {
	r := &Rays{width: width, height: height, xy: make([]float32, 0, 2*width*height*rays)}
	for v := 0; v < height; v++ {
		for u := 0; u < width; u++ {
			for k := 0; k < rays; k++ {
				row := (k * step) % rays
				pu := float64(u) - 0.5 + (float64(k)+0.5)/rays
				pv := float64(v) - 0.5 + (float64(row)+0.5)/rays
				x, y := l.undistort((pu-l.Ppx)/l.Fx, (pv-l.Ppy)/l.Fy)
				r.xy = append(r.xy, float32(x), float32(y))
			}
		}
	}
	return r
}

// Draw is a grey picture of the board placed at boardInCamera; a nil pose shows no
// board, only the background.
func (r *Rays) Draw(b Board, boardInCamera spatialmath.Pose) *image.Gray {
	img := image.NewGray(image.Rect(0, 0, r.width, r.height))
	if boardInCamera == nil {
		for i := range img.Pix {
			img.Pix[i] = background
		}
		return img
	}
	rot := boardInCamera.Orientation().RotationMatrix()
	c0, c1 := rot.Col(0), rot.Col(1)
	t := boardInCamera.Point()
	perPixel := rays
	for p := 0; p < r.width*r.height; p++ {
		sum := 0.0
		for s := 0; s < perPixel; s++ {
			i := 2 * (p*perPixel + s)
			sum += shade(b, c0, c1, t, float64(r.xy[i]), float64(r.xy[i+1]))
		}
		img.Pix[p] = uint8(math.Round(math.Max(0, math.Min(255, sum/float64(perPixel)))))
	}
	return img
}

// shade is the grey a ray sees: where it meets the board's plane, which square or the
// paper round it, or the background. It solves bx·c0 + by·c1 − λ·ray = −t.
func shade(b Board, c0, c1, t r3.Vector, rx, ry float64) float64 {
	d := r3.Vector{X: -rx, Y: -ry, Z: -1}
	det := c0.Dot(c1.Cross(d))
	if math.Abs(det) < 1e-15 {
		return background
	}
	rhs := t.Mul(-1)
	bx := rhs.Dot(c1.Cross(d)) / det
	by := c0.Dot(rhs.Cross(d)) / det
	lambda := c0.Dot(c1.Cross(rhs)) / det
	if lambda <= 0 {
		return background
	}
	x, y := bx/b.SquareMM, by/b.SquareMM
	cols, rows := float64(b.Columns), float64(b.Rows)
	switch {
	case x < -2 || y < -2 || x > cols+1 || y > rows+1:
		return background
	case x < -1 || y < -1 || x > cols || y > rows:
		return paper
	}
	if (int(math.Floor(x))+int(math.Floor(y)))%2 == 0 {
		return dark
	}
	return paper
}
