package simsegments

import (
	"bytes"
	"context"
	"math"
	"testing"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/services/vision"
	"go.viam.com/rdk/vision/viscapture"
)

func crate() Object {
	return Object{
		Label:       "crate",
		Translation: Vector{X: 100, Y: -50, Z: 600},
		Box:         Vector{X: 200, Y: 100, Z: 40},
		Spacing:     20,
	}
}

func service(t *testing.T, conf *Config) *Service {
	t.Helper()
	s, err := New(vision.Named("segments"), conf)
	if err != nil {
		t.Fatalf("New: %v", err)
	}
	return s
}

func TestServiceShouldFindEachObjectInItsBoxWithItsLabel(t *testing.T) {
	s := service(t, &Config{CameraName: "cam", Objects: []Object{crate()}})

	objects, err := s.GetObjectPointClouds(context.Background(), "cam", nil)

	if err != nil || len(objects) != 1 {
		t.Fatalf("GetObjectPointClouds = %v, %v", objects, err)
	}
	box := objects[0].Geometry
	if box.Label() != "crate" {
		t.Errorf("labelled %q", box.Label())
	}
	if c := box.Pose().Point(); c.X != 100 || c.Y != -50 || c.Z != 600 {
		t.Errorf("centred at %v", c)
	}
	proto := box.ToProtobuf().GetBox().GetDimsMm()
	if proto.GetX() != 200 || proto.GetY() != 100 || proto.GetZ() != 40 {
		t.Errorf("a box of %v", proto)
	}
}

func TestServiceShouldPutEveryPointOnItsBoxsFaces(t *testing.T) {
	s := service(t, &Config{Objects: []Object{crate()}})

	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)

	cloud := objects[0].PointCloud
	if cloud.Size() == 0 {
		t.Fatal("no points")
	}
	near := func(a, b float64) bool { return math.Abs(a-b) < 1e-6 }
	cloud.Iterate(0, 0, func(p r3.Vector, d pointcloud.Data) bool {
		x, y, z := p.X-100, p.Y+50, p.Z-600
		inside := math.Abs(x) <= 100+1e-6 && math.Abs(y) <= 50+1e-6 && math.Abs(z) <= 20+1e-6
		onFace := near(math.Abs(x), 100) || near(math.Abs(y), 50) || near(math.Abs(z), 20)
		if !inside || !onFace {
			t.Errorf("a point at %v is not on the box's faces", p)
			return false
		}
		return true
	})
}

func TestServiceShouldSpacePointsAsAsked(t *testing.T) {
	// A box 200 × 100 × 40 at 20 mm: 11 × 6 × 3 points on a grid, less the 9 × 4 × 1
	// inside it.
	s := service(t, &Config{Objects: []Object{crate()}})

	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)

	if got := objects[0].PointCloud.Size(); got != 11*6*3-9*4*1 {
		t.Errorf("%d points", got)
	}
}

func TestServiceShouldTurnAnObjectByItsOrientation(t *testing.T) {
	turned := crate()
	turned.Translation = Vector{}
	turned.Orientation = &Orientation{OZ: 1, Theta: 90}
	s := service(t, &Config{Objects: []Object{turned}})

	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)

	// Turned a quarter about z, the box's 200 mm runs along y.
	widest := 0.0
	objects[0].PointCloud.Iterate(0, 0, func(p r3.Vector, d pointcloud.Data) bool {
		widest = math.Max(widest, math.Abs(p.Y))
		return true
	})
	if math.Abs(widest-100) > 1e-6 {
		t.Errorf("reaches %v along y", widest)
	}
}

func TestServiceShouldColourPointsWhenAsked(t *testing.T) {
	coloured := crate()
	coloured.Color = "#c2410c"
	s := service(t, &Config{Objects: []Object{coloured}})

	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)

	if !objects[0].PointCloud.MetaData().HasColor {
		t.Fatal("no colour")
	}
	objects[0].PointCloud.Iterate(0, 0, func(p r3.Vector, d pointcloud.Data) bool {
		if r, g, b := d.RGB255(); r != 0xc2 || g != 0x41 || b != 0x0c {
			t.Errorf("coloured %d %d %d", r, g, b)
		}
		return false
	})
}

func TestServiceShouldSendItsPointsInMetresAsEveryCloudIs(t *testing.T) {
	s := service(t, &Config{Objects: []Object{crate()}})
	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)
	var buf bytes.Buffer

	if err := pointcloud.ToPCD(objects[0], &buf, pointcloud.PCDBinary); err != nil {
		t.Fatalf("ToPCD: %v", err)
	}
	back, err := pointcloud.ReadPCD(&buf, "")
	if err != nil {
		t.Fatalf("ReadPCD: %v", err)
	}

	if back.Size() != objects[0].PointCloud.Size() {
		t.Errorf("%d points back of %d", back.Size(), objects[0].PointCloud.Size())
	}
}

func TestServiceShouldSayItIsForItsCameraAndFindsObjectsIn3D(t *testing.T) {
	s := service(t, &Config{CameraName: "cam", Objects: []Object{crate()}})

	props, err := s.GetProperties(context.Background(), nil)

	if err != nil || !props.ObjectPCDsSupported || props.DetectionSupported ||
		props.ClassificationSupported || props.DefaultCamera == nil || *props.DefaultCamera != "cam" {
		t.Errorf("GetProperties = %+v, %v", props, err)
	}
}

func TestServiceShouldRefuseToDetectIn2D(t *testing.T) {
	s := service(t, &Config{Objects: []Object{crate()}})

	_, err := s.DetectionsFromCamera(context.Background(), "cam", nil)
	_, captured := s.CaptureAllFromCamera(context.Background(), "cam", viscapture.CaptureOptions{ReturnImage: true}, nil)

	if err == nil || captured == nil {
		t.Errorf("detected: %v, captured: %v", err, captured)
	}
}

func TestServiceShouldGiveItsObjectsThroughCaptureAll(t *testing.T) {
	s := service(t, &Config{Objects: []Object{crate(), crate()}})

	got, err := s.CaptureAllFromCamera(context.Background(), "cam", viscapture.CaptureOptions{ReturnObject: true}, nil)

	if err != nil || len(got.Objects) != 2 {
		t.Errorf("CaptureAllFromCamera = %v, %v", got.Objects, err)
	}
}

func TestDoCommandShouldReplaceTheObjects(t *testing.T) {
	s := service(t, &Config{Objects: []Object{crate()}})

	answer, err := s.DoCommand(context.Background(), map[string]interface{}{
		"objects": []interface{}{
			map[string]interface{}{"label": "cup", "translation": map[string]interface{}{"z": 300}, "box": map[string]interface{}{"x": 80, "y": 80, "z": 100}},
			map[string]interface{}{"label": "can", "box": map[string]interface{}{"x": 60, "y": 60, "z": 120}},
		},
	})
	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)

	if err != nil || answer["objects"] != 2 || len(objects) != 2 {
		t.Fatalf("DoCommand = %v, %v; then %d objects", answer, err, len(objects))
	}
	if objects[0].Geometry.Label() != "cup" || objects[0].Geometry.Pose().Point().Z != 300 {
		t.Errorf("first is %q at %v", objects[0].Geometry.Label(), objects[0].Geometry.Pose().Point())
	}
}

func TestDoCommandShouldKeepTheObjectsWhenGivenABadOne(t *testing.T) {
	s := service(t, &Config{Objects: []Object{crate()}})

	_, err := s.DoCommand(context.Background(), map[string]interface{}{
		"objects": []interface{}{map[string]interface{}{"label": "flat", "box": map[string]interface{}{"x": 10}}},
	})
	objects, _ := s.GetObjectPointClouds(context.Background(), "", nil)

	if err == nil || len(objects) != 1 || objects[0].Geometry.Label() != "crate" {
		t.Errorf("DoCommand = %v; then %d objects", err, len(objects))
	}
}

func TestValidateShouldRefuseWhatCannotBeBuilt(t *testing.T) {
	flat := crate()
	flat.Box.Z = 0
	backwards := crate()
	backwards.Spacing = -1
	grey := crate()
	grey.Color = "grey"
	dense := crate()
	dense.Box = Vector{X: 10000, Y: 10000, Z: 10000}
	dense.Spacing = 1

	for name, o := range map[string]Object{"flat": flat, "backwards": backwards, "grey": grey, "dense": dense} {
		if _, _, err := (&Config{Objects: []Object{o}}).Validate("services.0"); err == nil {
			t.Errorf("%s was accepted", name)
		}
	}
	if _, _, err := (&Config{Objects: []Object{crate()}}).Validate("services.0"); err != nil {
		t.Errorf("a good object was refused: %v", err)
	}
}
