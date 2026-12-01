package workbench

import (
	"bytes"
	"context"
	"image"
	"image/color"
	"image/jpeg"
	"math"
	"math/rand/v2"
	"sync"
	"time"

	"github.com/golang/geo/r3"

	"go.viam.com/rdk/components/camera"
	"go.viam.com/rdk/data"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
	"go.viam.com/rdk/utils"
)

// LidarModel is disrupt:sim:lidar.
var LidarModel = resource.NewModel("disrupt", "sim", "lidar")

// A Livox MID-360's field of view: all the way round, from 7° below its equator to 52°
// above, here as 32 rings of rays half a degree apart. On a G1 it sits upside down in the
// head, so its frame's z points down and it sees the floor round the robot.
const (
	lidarRings    = 32
	lidarLowest   = -7.0 // degrees
	lidarHighest  = 52.0
	lidarStep     = 0.5 // degrees of azimuth
	lidarNearest  = 300.0
	lidarFarthest = 40000.0
	lidarNoise    = 10.0 // millimetres, one standard deviation of range
	pictureSide   = 640
	pictureMetres = 10.0 // across the top-down picture
)

func init() {
	resource.RegisterComponent(camera.API, LidarModel, resource.Registration[camera.Camera, *BenchConfig]{
		Constructor: func(
			ctx context.Context,
			deps resource.Dependencies,
			conf resource.Config,
			logger logging.Logger,
		) (camera.Camera, error) {
			c, err := resource.NativeConfig[*BenchConfig](conf)
			if err != nil {
				return nil, err
			}
			place, err := placeOf(conf)
			if err != nil {
				return nil, err
			}
			return NewLidar(conf.ResourceName(), c.bench(), place), nil
		},
	})
}

// Lidar is the MID-360 on the robot's head, at its frame in the configuration.
type Lidar struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable
	bench string
	place spatialmath.Pose
	rays  []r3.Vector // every ray's direction in the lidar's frame

	mu      sync.Mutex
	rng     *rand.Rand
	points  []r3.Vector // the last scan, in the lidar's frame
	scanned time.Time
}

// NewLidar is a lidar at `place` in the world.
func NewLidar(name resource.Name, bench string, place spatialmath.Pose) *Lidar {
	l := &Lidar{Named: name.AsNamed(), bench: bench, place: place,
		rng: rand.New(rand.NewPCG(uint64(time.Now().UnixNano()), 7))}
	for ring := 0; ring < lidarRings; ring++ {
		el := (lidarLowest + (lidarHighest-lidarLowest)*float64(ring)/float64(lidarRings-1)) * math.Pi / 180
		for az := 0.0; az < 360; az += lidarStep {
			a := az * math.Pi / 180
			l.rays = append(l.rays, r3.Vector{X: math.Cos(el) * math.Cos(a), Y: math.Cos(el) * math.Sin(a), Z: math.Sin(el)})
		}
	}
	return l
}

// hitBox is how far along the ray from o along unit d it meets the box, or +Inf.
func hitBox(b box, o, d r3.Vector) float64 {
	lo := b.local(o)
	ld := r3.Vector{X: d.Dot(b.ax[0]), Y: d.Dot(b.ax[1]), Z: d.Dot(b.ax[2])}
	t0, t1 := 0.0, math.Inf(1)
	for k, h := range []float64{b.half.X, b.half.Y, b.half.Z} {
		s := []float64{lo.X, lo.Y, lo.Z}[k]
		v := []float64{ld.X, ld.Y, ld.Z}[k]
		if math.Abs(v) < 1e-12 {
			if s < -h || s > h {
				return math.Inf(1)
			}
			continue
		}
		ta, tb := (-h-s)/v, (h-s)/v
		if ta > tb {
			ta, tb = tb, ta
		}
		t0, t1 = math.Max(t0, ta), math.Min(t1, tb)
		if t0 > t1 {
			return math.Inf(1)
		}
	}
	if t0 <= 0 {
		return math.Inf(1)
	}
	return t0
}

// hitCapsule is how far along the ray from o along unit d it meets the capsule from a to
// b of radius r, or +Inf.
func hitCapsule(a, b r3.Vector, r float64, o, d r3.Vector) float64 {
	ba := b.Sub(a)
	oa := o.Sub(a)
	baba, bard, baoa := ba.Dot(ba), ba.Dot(d), ba.Dot(oa)
	rdoa, oaoa := d.Dot(oa), oa.Dot(oa)
	qa := baba - bard*bard
	qb := baba*rdoa - baoa*bard
	qc := baba*oaoa - baoa*baoa - r*r*baba
	h := qb*qb - qa*qc
	if baba < 1e-9 {
		h = 0
	}
	if h < 0 {
		return math.Inf(1)
	}
	t := math.Inf(1)
	along := -1.0
	if qa > 1e-12 {
		t = (-qb - math.Sqrt(h)) / qa
		along = baoa + t*bard
	}
	if qa <= 1e-12 || along <= 0 || along >= baba {
		oc := oa
		if along > 0 {
			oc = o.Sub(b)
		}
		b2 := d.Dot(oc)
		c2 := oc.Dot(oc) - r*r
		h2 := b2*b2 - c2
		if h2 <= 0 {
			return math.Inf(1)
		}
		t = -b2 - math.Sqrt(h2)
	}
	if t <= 0 {
		return math.Inf(1)
	}
	return t
}

// hitPlane is how far along the ray from o along unit d it meets the plane through p
// facing n, from the side n faces, or +Inf.
func hitPlane(p, n, o, d r3.Vector) float64 {
	den := d.Dot(n)
	if den >= -1e-12 {
		return math.Inf(1)
	}
	t := p.Sub(o).Dot(n) / den
	if t <= 0 {
		return math.Inf(1)
	}
	return t
}

// The room's floor, ceiling and walls, facing in.
var room = []struct{ p, n r3.Vector }{
	{r3.Vector{}, r3.Vector{Z: 1}},
	{r3.Vector{Z: roomZ}, r3.Vector{Z: -1}},
	{r3.Vector{X: roomXMin}, r3.Vector{X: 1}},
	{r3.Vector{X: roomXMax}, r3.Vector{X: -1}},
	{r3.Vector{Y: roomYMin}, r3.Vector{Y: 1}},
	{r3.Vector{Y: roomYMax}, r3.Vector{Y: -1}},
}

// scan casts every ray into the world as `v` has it, and answers the points hit, in the
// lidar's frame.
func (l *Lidar) scan(v view) []r3.Vector {
	o := l.place.Point()
	rot := l.place.Orientation().RotationMatrix()
	boxes := v.w.boxes()
	person := personLimbs(v.w.person)
	points := make([]r3.Vector, 0, len(l.rays))
	for _, local := range l.rays {
		d := rot.Mul(local)
		t := math.Inf(1)
		for _, plane := range room {
			t = math.Min(t, hitPlane(plane.p, plane.n, o, d))
		}
		for _, b := range boxes {
			t = math.Min(t, hitBox(b, o, d))
		}
		for _, p := range person {
			b := p.b
			if p.kind == sphereLimb {
				b = p.a
			}
			t = math.Min(t, hitCapsule(p.a, b, p.r, o, d))
		}
		if t < lidarNearest || t > lidarFarthest {
			continue
		}
		points = append(points, local.Mul(t+l.rng.NormFloat64()*lidarNoise))
	}
	return points
}

// latest is the last scan, cast afresh at most ten times a second.
func (l *Lidar) latest() ([]r3.Vector, time.Time, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.points == nil || time.Since(l.scanned) >= fresh {
		b, err := benchNamed(l.bench)
		if err != nil {
			return nil, time.Time{}, err
		}
		v := b.look()
		l.points, l.scanned = l.scan(v), v.at
	}
	return l.points, l.scanned, nil
}

// NextPointCloud is the latest scan, in millimetres in the lidar's frame.
func (l *Lidar) NextPointCloud(ctx context.Context, extra map[string]interface{}) (pointcloud.PointCloud, error) {
	points, _, err := l.latest()
	if err != nil {
		return nil, err
	}
	pc := pointcloud.NewBasicEmpty()
	for _, p := range points {
		if err := pc.Set(p, pointcloud.NewBasicData()); err != nil {
			return nil, err
		}
	}
	return pc, nil
}

// Images is the latest scan seen from above, north up: x to the right and y up in the
// world, the lidar in the middle, a ring every metre, each point grey by its height,
// darker the higher.
func (l *Lidar) Images(
	ctx context.Context,
	filterSourceNames []string,
	extra map[string]interface{},
) ([]camera.NamedImage, resource.ResponseMetadata, error) {
	points, at, err := l.latest()
	if err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	img := topDown(l.place, points)
	var encoded bytes.Buffer
	if err := jpeg.Encode(&encoded, img, &jpeg.Options{Quality: 85}); err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	named, err := camera.NamedImageFromBytes(encoded.Bytes(), "", utils.MimeTypeJPEG, data.Annotations{})
	if err != nil {
		return nil, resource.ResponseMetadata{}, err
	}
	return []camera.NamedImage{named}, resource.ResponseMetadata{CapturedAt: at}, nil
}

// topDown draws `points`, in the frame of a lidar at `place`, seen from above.
func topDown(place spatialmath.Pose, points []r3.Vector) *image.RGBA {
	img := image.NewRGBA(image.Rect(0, 0, pictureSide, pictureSide))
	for i := range img.Pix {
		img.Pix[i] = 255
	}
	perMm := pictureSide / (pictureMetres * 1000)
	mid := float64(pictureSide) / 2
	ringGrey := color.RGBA{222, 222, 226, 255}
	for metre := 1.0; metre <= pictureMetres/2*1.42; metre++ {
		r := metre * 1000 * perMm
		for a := 0.0; a < 2*math.Pi; a += 0.5 / r {
			x, y := int(mid+r*math.Cos(a)), int(mid-r*math.Sin(a))
			if x >= 0 && y >= 0 && x < pictureSide && y < pictureSide {
				img.SetRGBA(x, y, ringGrey)
			}
		}
	}
	o := place.Point()
	for _, p := range points {
		w := spatialmath.Compose(place, spatialmath.NewPoseFromPoint(p)).Point()
		x := mid + (w.X-o.X)*perMm
		y := mid - (w.Y-o.Y)*perMm
		k := math.Max(0, math.Min(1, w.Z/2000))
		grey := uint8(165 - 150*k)
		c := color.RGBA{grey, grey, grey, 255}
		for dy := 0; dy < 2; dy++ {
			for dx := 0; dx < 2; dx++ {
				px, py := int(x)+dx, int(y)+dy
				if px >= 0 && py >= 0 && px < pictureSide && py < pictureSide {
					img.SetRGBA(px, py, c)
				}
			}
		}
	}
	ink := color.RGBA{40, 40, 46, 255}
	for d := -6; d <= 6; d++ {
		img.SetRGBA(int(mid)+d, int(mid), ink)
		img.SetRGBA(int(mid), int(mid)+d, ink)
	}
	return img
}

// Properties says it gives point clouds, and pictures of them from above.
func (l *Lidar) Properties(ctx context.Context) (camera.Properties, error) {
	return camera.Properties{
		SupportsPCD: true,
		ImageType:   camera.ColorStream,
		MimeTypes:   []string{utils.MimeTypeJPEG, utils.MimeTypePCD},
	}, nil
}

// Geometries is empty.
func (l *Lidar) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	return nil, nil
}
