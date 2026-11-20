package clockcamera

import (
	"image"
	"image/color"
	"image/draw"
	"time"

	"golang.org/x/image/font"
	"golang.org/x/image/font/basicfont"
	"golang.org/x/image/math/fixed"
)

// The code in the top half of each picture: Rows × Columns cells, each black for 0 or
// white for 1, read left to right and top to bottom. The first TimeBits are the time
// the picture was taken, in milliseconds since 1970, most significant bit first; the
// last CheckBits are the sum of its eleven 4-bit groups, modulo 16, so a picture read
// wrongly is not taken for another time.
const (
	Rows      = 4
	Columns   = 12
	TimeBits  = 44
	CheckBits = 4
)

var (
	dark  = color.Gray{Y: 0x10}
	light = color.Gray{Y: 0xf0}
	grey  = color.Gray{Y: 0x80}
)

// check is the sum of the eleven 4-bit groups of ms, modulo 16.
func check(ms int64) int64 {
	var sum int64
	for i := 0; i < TimeBits/4; i++ {
		sum += (ms >> (4 * i)) & 0xf
	}
	return sum & 0xf
}

// bits is ms and its check, most significant first.
func bits(ms int64) [Rows * Columns]bool {
	word := (ms&(1<<TimeBits-1))<<CheckBits | check(ms)
	var out [Rows * Columns]bool
	for i := range out {
		out[i] = word>>(len(out)-1-i)&1 == 1
	}
	return out
}

// cell is the rectangle of cell i of the code in a picture of the given size.
func cell(i, width, height int) image.Rectangle {
	row, column := i/Columns, i%Columns
	band := height / 2
	return image.Rect(
		column*width/Columns, row*band/Rows,
		(column+1)*width/Columns, (row+1)*band/Rows,
	)
}

// Draw makes the picture taken at `at`: the code of its time in the top half, the
// time written out below it in UTC, and a bar that sweeps across once a second, so
// it looks like video and a person can read it too.
func Draw(at time.Time, width, height int) *image.Gray {
	img := image.NewGray(image.Rect(0, 0, width, height))
	draw.Draw(img, img.Bounds(), &image.Uniform{C: grey}, image.Point{}, draw.Src)
	for i, on := range bits(at.UnixMilli()) {
		shade := dark
		if on {
			shade = light
		}
		draw.Draw(img, cell(i, width, height), &image.Uniform{C: shade}, image.Point{}, draw.Src)
	}

	// The time, drawn small and scaled up whole pixels at a time.
	words := at.UTC().Format("15:04:05.000")
	face := basicfont.Face7x13
	small := image.NewGray(image.Rect(0, 0, len(words)*face.Advance, face.Height))
	drawer := font.Drawer{
		Dst:  small,
		Src:  &image.Uniform{C: light},
		Face: face,
		Dot:  fixed.P(0, face.Ascent),
	}
	drawer.DrawString(words)
	scale := min(width*9/10/small.Bounds().Dx(), height*3/10/small.Bounds().Dy())
	if scale >= 1 {
		left := (width - small.Bounds().Dx()*scale) / 2
		top := height/2 + height/20
		for y := 0; y < small.Bounds().Dy(); y++ {
			for x := 0; x < small.Bounds().Dx(); x++ {
				if small.GrayAt(x, y).Y == 0 {
					continue
				}
				spot := image.Rect(left+x*scale, top+y*scale, left+(x+1)*scale, top+(y+1)*scale)
				draw.Draw(img, spot, &image.Uniform{C: light}, image.Point{}, draw.Src)
			}
		}
	}

	sweep := int(at.UnixMilli()%1000) * width / 1000
	bar := image.Rect(sweep, height*19/20, min(sweep+width/50+1, width), height)
	draw.Draw(img, bar, &image.Uniform{C: light}, image.Point{}, draw.Src)
	return img
}

// Read gives the time a picture made by Draw was taken, in milliseconds since 1970,
// reading the middle of each cell. ok is false when its check does not match.
func Read(img image.Image) (ms int64, ok bool) {
	b := img.Bounds()
	var word int64
	for i := 0; i < Rows*Columns; i++ {
		c := cell(i, b.Dx(), b.Dy())
		middle := image.Pt(b.Min.X+(c.Min.X+c.Max.X)/2, b.Min.Y+(c.Min.Y+c.Max.Y)/2)
		y := color.GrayModel.Convert(img.At(middle.X, middle.Y)).(color.Gray).Y
		word <<= 1
		if y >= 0x80 {
			word |= 1
		}
	}
	ms = word >> CheckBits
	return ms, word&(1<<CheckBits-1) == check(ms)
}
