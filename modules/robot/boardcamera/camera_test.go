package boardcamera

import (
	"bytes"
	"context"
	"image"
	"image/jpeg"
	"math"
	"testing"
	"time"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/rimage/transform"
	"go.viam.com/rdk/spatialmath"
)

var lens = Lens{Fx: 600, Fy: 596, Ppx: 321.5, Ppy: 238.2, Rk1: -0.2, Rk2: 0.06, Tp1: 0.001, Tp2: -0.0005}

var board = Board{Columns: 9, Rows: 6, SquareMM: 25}

// facing is a board 500 mm in front of the camera, its face toward it, its middle on
// the axis: board x along the camera's x, board y along the camera's −y.
var facing = Pose{
	Translation: Vector{X: -100, Y: 62.5, Z: 500},
	Orientation: &Orientation{OX: 0, OY: 0, OZ: -1, Theta: 180},
}

func config() Config {
	return Config{
		Lens:   lens,
		Board:  board,
		Waving: []Pose{facing, {Translation: Vector{X: -60, Y: 40, Z: 450}, Orientation: &Orientation{OX: 0.2, OY: 0.1, OZ: -1, Theta: 170}}},
		Rest: &Pose{
			Translation: Vector{X: -100, Y: -62.5, Z: 0},
		},
		// Straight above the board's rest, a metre up, looking down.
		Place: Pose{
			Translation: Vector{X: 0, Y: 0, Z: 1000},
			Orientation: &Orientation{OX: 0, OY: 0, OZ: -1, Theta: 0},
		},
		PeriodMs: 600,
	}
}

func newCamera(t *testing.T, conf Config, now func() time.Time) *Camera {
	t.Helper()
	if _, _, err := conf.Validate(""); err != nil {
		t.Fatal(err)
	}
	c, err := New(camera.Named("board"), conf, now)
	if err != nil {
		t.Fatal(err)
	}
	return c
}

// corner is where the camera puts inner corner (column, row) of the board at pose.
func corner(t *testing.T, pose spatialmath.Pose, column, row int) (float64, float64) {
	t.Helper()
	p := spatialmath.Compose(pose, spatialmath.NewPoseFromPoint(r3.Vector{X: float64(column) * board.SquareMM, Y: float64(row) * board.SquareMM})).Point()
	u, v, ok := lens.Project(p)
	if !ok {
		t.Fatalf("corner (%d, %d) is behind the camera", column, row)
	}
	return u, v
}

func grey(img *image.Gray, u, v float64) uint8 {
	return img.GrayAt(int(math.Round(u)), int(math.Round(v))).Y
}

func TestDrawShouldPutTheDarkSquareBesideTheOriginAndPaperBesideIt(t *testing.T) {
	rays := NewRays(lens, 640, 480)
	pose := facing.Pose()

	img := rays.Draw(board, pose)

	u0, v0 := corner(t, pose, 0, 0)
	u1, v1 := corner(t, pose, 1, 1)
	u2, _ := corner(t, pose, 2, 1)
	if g := grey(img, (u0+u1)/2, (v0+v1)/2); g > 60 {
		t.Fatalf("square (0, 0) is %d, want dark", g)
	}
	if g := grey(img, (u1+u2)/2, (v0+v1)/2); g < 200 {
		t.Fatalf("square (1, 0) is %d, want paper", g)
	}
}

func TestDrawShouldBlurAnEdgeByTheAreaEachSideCovers(t *testing.T) {
	rays := NewRays(lens, 640, 480)
	pose := facing.Pose()
	img := rays.Draw(board, pose)

	// Somewhere along an edge between a dark square and a light one there is a pixel
	// part way between the two, or the edge would be no finer than a pixel.
	u0, v0 := corner(t, pose, 1, 0)
	u1, _ := corner(t, pose, 2, 0)
	found := false
	for dv := -2.0; dv <= 2; dv++ {
		g := grey(img, (u0+u1)/2, v0+dv)
		if g > 40 && g < 215 {
			found = true
		}
	}
	if !found {
		t.Fatal("no pixel on the edge was between ink and paper")
	}
}

func TestBoardInCameraShouldStepThroughTheWavingPosesByTheClock(t *testing.T) {
	at := time.UnixMilli(1_800_000_000_000) // a multiple of 600 ms
	c := newCamera(t, config(), func() time.Time { return at })

	first := c.BoardInCamera(at)
	stillFirst := c.BoardInCamera(at.Add(599 * time.Millisecond))
	second := c.BoardInCamera(at.Add(600 * time.Millisecond))

	if !spatialmath.PoseAlmostEqual(first, facing.Pose()) || !spatialmath.PoseAlmostEqual(stillFirst, first) {
		t.Fatalf("the first pose was %v then %v", first, stillFirst)
	}
	if spatialmath.PoseAlmostEqual(second, first) {
		t.Fatal("the board did not move on after a period")
	}
}

func TestDoCommandShouldPutTheBoardDownWhereItRestsSeenFromWhereTheCameraIs(t *testing.T) {
	c := newCamera(t, config(), time.Now)

	answer, err := c.DoCommand(context.Background(), map[string]interface{}{"put_down": true})
	if err != nil || answer["board"] != "rest" {
		t.Fatalf("answered %v, %v", answer, err)
	}
	seen := c.BoardInCamera(time.Now())

	// The camera looks straight down from a metre up, so the board's origin is a metre
	// in front of it, and its middle is on the axis.
	middle := spatialmath.Compose(seen, spatialmath.NewPoseFromPoint(r3.Vector{X: 100, Y: 62.5})).Point()
	if math.Abs(middle.Z-1000) > 1e-6 || math.Hypot(middle.X, middle.Y) > 1e-6 {
		t.Fatalf("the board's middle is at %v in the camera's frame", middle)
	}

	answer, err = c.DoCommand(context.Background(), map[string]interface{}{"pick_up": true})
	if err != nil || answer["board"] != "waving" {
		t.Fatalf("answered %v, %v", answer, err)
	}
}

func TestImagesShouldAnswerWithAJPEGOfTheBoardTakenNow(t *testing.T) {
	at := time.UnixMilli(1_800_000_000_000)
	c := newCamera(t, config(), func() time.Time { return at })

	images, meta, err := c.Images(context.Background(), nil, nil)
	if err != nil || len(images) != 1 {
		t.Fatalf("got %d pictures, %v", len(images), err)
	}
	raw, err := images[0].Bytes(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	decoded, err := jpeg.Decode(bytes.NewReader(raw))
	if err != nil {
		t.Fatal(err)
	}
	if decoded.Bounds().Dx() != 640 || decoded.Bounds().Dy() != 480 || !meta.CapturedAt.Equal(at) {
		t.Fatalf("a %v picture taken at %v", decoded.Bounds(), meta.CapturedAt)
	}
	u0, v0 := corner(t, facing.Pose(), 0, 0)
	u1, v1 := corner(t, facing.Pose(), 1, 1)
	r, _, _, _ := decoded.At(int(math.Round((u0+u1)/2)), int(math.Round((v0+v1)/2))).RGBA()
	if r>>8 > 60 {
		t.Fatalf("square (0, 0) came through the JPEG as %d", r>>8)
	}
}

func TestPropertiesShouldReportWhatTheConfigurationSaysNotWhatTheLensIs(t *testing.T) {
	conf := config()
	conf.Intrinsics = &transform.PinholeCameraIntrinsics{Width: 640, Height: 480, Fx: 500, Fy: 500, Ppx: 320, Ppy: 240}
	conf.Distortion = &transform.BrownConrady{RadialK1: -0.1}
	c := newCamera(t, conf, time.Now)

	props, err := c.Properties(context.Background())

	if err != nil || props.IntrinsicParams == nil || props.IntrinsicParams.Fx != 500 {
		t.Fatalf("reported %+v, %v", props.IntrinsicParams, err)
	}
	if bc, ok := props.DistortionParams.(*transform.BrownConrady); !ok || bc.RadialK1 != -0.1 {
		t.Fatalf("reported distortion %+v", props.DistortionParams)
	}
}

func TestValidateShouldRefuseABoardWithNowhereToBe(t *testing.T) {
	conf := config()
	conf.Waving = nil
	conf.Rest = nil
	if _, _, err := conf.Validate(""); err == nil {
		t.Fatal("a board with nowhere to be was accepted")
	}
}

func TestUndistortShouldUndoDistort(t *testing.T) {
	x, y := lens.Distort(0.4, -0.3)
	bx, by := lens.undistort(x, y)
	if math.Abs(bx-0.4) > 1e-9 || math.Abs(by+0.3) > 1e-9 {
		t.Fatalf("got back %v, %v", bx, by)
	}
}
