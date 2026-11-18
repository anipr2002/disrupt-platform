// Spike: what a stock viam-server's vision services return, how long each call takes,
// and whether CaptureAllFromCamera pairs its results with the picture they came from.
//
// Throwaway. Talks raw gRPC, as the app's Rust connection does, so the answers are
// the messages viam-server sends and not what an SDK makes of them.
//
//	go run . shapes shapes.png        # write the fixture picture
//	viam-server -config machine.json  # in another terminal
//	go run . probe localhost:18096    # everything below
package main

import (
	"bytes"
	"context"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"image/jpeg"
	"image/png"
	"os"
	"sort"
	"time"

	commonpb "go.viam.com/api/common/v1"
	camerapb "go.viam.com/api/component/camera/v1"
	robotpb "go.viam.com/api/robot/v1"
	visionpb "go.viam.com/api/service/vision/v1"
	"go.viam.com/rdk/logging"
	"go.viam.com/utils/rpc"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"
)

func main() {
	switch os.Args[1] {
	case "shapes":
		must(writeShapes(os.Args[2]))
	case "probe":
		must(probe(os.Args[2]))
	}
}

func must(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

// writeShapes draws the fixture: a red square and a blue bar on white, at places a
// test can name exactly.
func writeShapes(path string) error {
	img := image.NewRGBA(image.Rect(0, 0, 640, 480))
	draw.Draw(img, img.Bounds(), image.NewUniform(color.White), image.Point{}, draw.Src)
	draw.Draw(img, image.Rect(80, 120, 240, 280), image.NewUniform(color.RGBA{220, 30, 30, 255}), image.Point{}, draw.Src)
	draw.Draw(img, image.Rect(400, 160, 560, 360), image.NewUniform(color.RGBA{30, 60, 220, 255}), image.Point{}, draw.Src)
	f, err := os.Create(path)
	if err != nil {
		return err
	}
	defer f.Close()
	return png.Encode(f, img)
}

func show(m proto.Message) string {
	b, _ := protojson.MarshalOptions{EmitUnpopulated: false}.Marshal(m)
	return string(b)
}

// timed calls f n times and reports the median, 90th percentile and worst, and how
// many a second that allows one after another.
func timed(label string, n int, f func() error) {
	var ds []time.Duration
	var firstErr error
	start := time.Now()
	for i := 0; i < n; i++ {
		t := time.Now()
		if err := f(); err != nil && firstErr == nil {
			firstErr = err
		}
		ds = append(ds, time.Since(t))
	}
	total := time.Since(start)
	sort.Slice(ds, func(i, j int) bool { return ds[i] < ds[j] })
	ms := func(d time.Duration) float64 { return float64(d.Microseconds()) / 1000 }
	fmt.Printf("%-58s n=%d median=%.2fms p90=%.2fms worst=%.2fms rate=%.0f/s",
		label, n, ms(ds[n/2]), ms(ds[n*9/10]), ms(ds[n-1]), float64(n)/total.Seconds())
	if firstErr != nil {
		fmt.Printf(" error=%q", firstErr.Error())
	}
	fmt.Println()
}

func probe(address string) error {
	ctx := context.Background()
	logger := logging.NewLogger("spike")
	logger.SetLevel(logging.WARN)
	conn, err := rpc.DialDirectGRPC(ctx, address, logger, rpc.WithInsecure())
	if err != nil {
		return err
	}
	defer conn.Close()
	robot := robotpb.NewRobotServiceClient(conn)
	cams := camerapb.NewCameraServiceClient(conn)
	vis := visionpb.NewVisionServiceClient(conn)

	fmt.Println("== resources")
	names, err := robot.ResourceNames(ctx, &robotpb.ResourceNamesRequest{})
	if err != nil {
		return err
	}
	var services []string
	for _, n := range names.Resources {
		fmt.Printf("  %s:%s:%s/%s\n", n.Namespace, n.Type, n.Subtype, n.Name)
		if n.Subtype == "vision" {
			services = append(services, n.Name)
		}
	}
	sort.Strings(services)

	fmt.Println("== machine status of anything failed")
	st, err := robot.GetMachineStatus(ctx, &robotpb.GetMachineStatusRequest{})
	if err == nil {
		for _, r := range st.Resources {
			if r.Error != "" {
				fmt.Printf("  %s/%s: %s\n", r.Name.Subtype, r.Name.Name, r.Error)
			}
		}
	}

	fmt.Println("== properties")
	for _, s := range services {
		p, err := vis.GetProperties(ctx, &visionpb.GetPropertiesRequest{Name: s})
		fmt.Printf("  %s: %s err=%v\n", s, show(p), err)
	}

	cases := []struct{ service, camera string }{
		{"fake-vision", "cam"},
		{"yellow", "cam"},
		{"red", "shapes"},
		{"moving-yellow", "anim"},
	}
	fmt.Println("== one answer of each")
	for _, c := range cases {
		d, err := vis.GetDetectionsFromCamera(ctx, &visionpb.GetDetectionsFromCameraRequest{Name: c.service, CameraName: c.camera})
		fmt.Printf("  %s on %s GetDetectionsFromCamera: %s err=%v\n", c.service, c.camera, show(d), err)
		cl, err := vis.GetClassificationsFromCamera(ctx, &visionpb.GetClassificationsFromCameraRequest{Name: c.service, CameraName: c.camera, N: 5})
		fmt.Printf("  %s on %s GetClassificationsFromCamera: %s err=%v\n", c.service, c.camera, show(cl), err)
		o, err := vis.GetObjectPointClouds(ctx, &visionpb.GetObjectPointCloudsRequest{Name: c.service, CameraName: c.camera, MimeType: "pointcloud/pcd"})
		fmt.Printf("  %s on %s GetObjectPointClouds: objects=%d err=%v\n", c.service, c.camera, len(o.GetObjects()), err)
		d3, err := vis.GetDetections3D(ctx, &visionpb.GetDetections3DRequest{Name: c.service, CameraName: c.camera})
		fmt.Printf("  %s on %s GetDetections3D: n=%d err=%v\n", c.service, c.camera, len(d3.GetDetections_3D()), err)
		all, err := vis.CaptureAllFromCamera(ctx, &visionpb.CaptureAllFromCameraRequest{
			Name: c.service, CameraName: c.camera, ReturnImage: true, ReturnDetections: true, ReturnClassifications: true,
		})
		if err == nil {
			img := all.Image
			fmt.Printf("  %s on %s CaptureAllFromCamera: image=%s %d bytes source=%q detections=%s classifications=%s\n",
				c.service, c.camera, img.GetMimeType(), len(img.GetImage()), img.GetSourceName(),
				show(&visionpb.GetDetectionsResponse{Detections: all.Detections}),
				show(&visionpb.GetClassificationsResponse{Classifications: all.Classifications}))
		} else {
			fmt.Printf("  %s on %s CaptureAllFromCamera: err=%v\n", c.service, c.camera, err)
		}
		all3, err := vis.CaptureAllFromCamera(ctx, &visionpb.CaptureAllFromCameraRequest{
			Name: c.service, CameraName: c.camera, ReturnObjectPointClouds: true,
		})
		fmt.Printf("  %s on %s CaptureAll asking for point clouds only: objects=%d err=%v\n", c.service, c.camera, len(all3.GetObjects()), err)
	}
	// A camera that is not the service's own.
	d, err := vis.GetDetectionsFromCamera(ctx, &visionpb.GetDetectionsFromCameraRequest{Name: "red", CameraName: "cam"})
	fmt.Printf("  red on cam (not its camera) GetDetectionsFromCamera: %s err=%v\n", show(d), err)
	d, err = vis.GetDetectionsFromCamera(ctx, &visionpb.GetDetectionsFromCameraRequest{Name: "red"})
	fmt.Printf("  red with no camera named: %s err=%v\n", show(d), err)
	d, err = vis.GetDetectionsFromCamera(ctx, &visionpb.GetDetectionsFromCameraRequest{Name: "fake-vision"})
	fmt.Printf("  fake-vision with no camera named: %s err=%v\n", show(d), err)

	fmt.Println("== timings, one call after another")
	n := 100
	for _, c := range cases {
		cam := c.camera
		timed("GetImages "+cam, n, func() error {
			_, err := cams.GetImages(ctx, &camerapb.GetImagesRequest{Name: cam})
			return err
		})
	}
	for _, c := range cases {
		c := c
		timed(fmt.Sprintf("GetDetectionsFromCamera %s/%s", c.service, c.camera), n, func() error {
			_, err := vis.GetDetectionsFromCamera(ctx, &visionpb.GetDetectionsFromCameraRequest{Name: c.service, CameraName: c.camera})
			return err
		})
		timed(fmt.Sprintf("GetClassificationsFromCamera %s/%s", c.service, c.camera), n, func() error {
			_, err := vis.GetClassificationsFromCamera(ctx, &visionpb.GetClassificationsFromCameraRequest{Name: c.service, CameraName: c.camera, N: 5})
			return err
		})
		timed(fmt.Sprintf("CaptureAll image+detections+classifications %s/%s", c.service, c.camera), n, func() error {
			_, err := vis.CaptureAllFromCamera(ctx, &visionpb.CaptureAllFromCameraRequest{
				Name: c.service, CameraName: c.camera, ReturnImage: true, ReturnDetections: true, ReturnClassifications: true,
			})
			return err
		})
		// The picture from GetImages, handed back to the service.
		imgs, err := cams.GetImages(ctx, &camerapb.GetImagesRequest{Name: c.camera})
		if err != nil {
			return err
		}
		pic := imgs.Images[0]
		timed(fmt.Sprintf("GetDetections on a picture we hold %s/%s", c.service, c.camera), n, func() error {
			_, err := vis.GetDetections(ctx, &visionpb.GetDetectionsRequest{Name: c.service, Image: pic.Image, MimeType: pic.MimeType})
			return err
		})
	}

	fmt.Println("== does CaptureAll pair results with its picture? (animated camera, 40 rounds each)")
	// The animated camera slides its picture one pixel every 20 ms, so the left edge of
	// the yellow box says when the picture was taken. JPEG blurs the box's other edges.
	var paired, apart []int64
	for i := 0; i < 40; i++ {
		all, err := vis.CaptureAllFromCamera(ctx, &visionpb.CaptureAllFromCameraRequest{
			Name: "moving-yellow", CameraName: "anim", ReturnImage: true, ReturnDetections: true,
		})
		if err != nil {
			return err
		}
		again, err := vis.GetDetections(ctx, &visionpb.GetDetectionsRequest{
			Name: "moving-yellow", Image: all.Image.Image, MimeType: all.Image.MimeType,
		})
		if err != nil {
			return err
		}
		paired = append(paired, edgeShift(all.Detections, again.Detections))
		imgs, err := cams.GetImages(ctx, &camerapb.GetImagesRequest{Name: "anim"})
		if err != nil {
			return err
		}
		time.Sleep(100 * time.Millisecond) // as a slow detector would take
		fromCam, err := vis.GetDetectionsFromCamera(ctx, &visionpb.GetDetectionsFromCameraRequest{Name: "moving-yellow", CameraName: "anim"})
		if err != nil {
			return err
		}
		onPicture, err := vis.GetDetections(ctx, &visionpb.GetDetectionsRequest{
			Name: "moving-yellow", Image: imgs.Images[0].Image, MimeType: imgs.Images[0].MimeType,
		})
		if err != nil {
			return err
		}
		apart = append(apart, edgeShift(fromCam.Detections, onPicture.Detections))
	}
	fmt.Printf("  CaptureAll's box against a detection on the picture it returned, left edge moved by px: %v\n", paired)
	fmt.Printf("  GetImages, 100 ms, GetDetectionsFromCamera, left edge moved by px: %v\n", apart)

	fmt.Println("== the picture CaptureAll returns")
	all, err := vis.CaptureAllFromCamera(ctx, &visionpb.CaptureAllFromCameraRequest{Name: "red", CameraName: "shapes", ReturnImage: true, ReturnDetections: true})
	if err != nil {
		return err
	}
	cfg, format, err := image.DecodeConfig(bytes.NewReader(all.Image.Image))
	fmt.Printf("  %s %dx%d err=%v\n", format, cfg.Width, cfg.Height, err)
	_ = jpeg.DefaultQuality

	fmt.Println("== concurrent: GetImages on cam while CaptureAll runs on anim, 2 s")
	ctx2, cancel := context.WithTimeout(ctx, 2*time.Second)
	defer cancel()
	count := 0
	done := make(chan int)
	go func() {
		k := 0
		for ctx2.Err() == nil {
			if _, err := vis.CaptureAllFromCamera(ctx2, &visionpb.CaptureAllFromCameraRequest{Name: "moving-yellow", CameraName: "anim", ReturnImage: true, ReturnDetections: true}); err == nil {
				k++
			}
		}
		done <- k
	}()
	for ctx2.Err() == nil {
		if _, err := cams.GetImages(ctx2, &camerapb.GetImagesRequest{Name: "cam"}); err == nil {
			count++
		}
	}
	fmt.Printf("  GetImages cam: %d in 2 s; CaptureAll anim: %d in 2 s\n", count, <-done)
	_ = commonpb.Vector3{}
	return nil
}

// edgeShift is how far the left edge of the box nearest the right moved from a to b.
func edgeShift(a, b []*visionpb.Detection) int64 {
	right := func(ds []*visionpb.Detection) int64 {
		var best int64 = -1
		for _, d := range ds {
			if d.GetXMin() > best {
				best = d.GetXMin()
			}
		}
		return best
	}
	return right(a) - right(b)
}

func boxes(ds []*visionpb.Detection) string {
	s := ""
	for _, d := range ds {
		s += fmt.Sprintf("[%s %d,%d-%d,%d %.3f]", d.ClassName, d.GetXMin(), d.GetYMin(), d.GetXMax(), d.GetYMax(), d.Confidence)
	}
	return s
}

func boxesClose(a, b []*visionpb.Detection, px int64) bool {
	if len(a) != len(b) {
		return false
	}
	abs := func(x int64) int64 {
		if x < 0 {
			return -x
		}
		return x
	}
	for i := range a {
		if abs(a[i].GetXMin()-b[i].GetXMin()) > px || abs(a[i].GetXMax()-b[i].GetXMax()) > px ||
			abs(a[i].GetYMin()-b[i].GetYMin()) > px || abs(a[i].GetYMax()-b[i].GetYMax()) > px {
			return false
		}
	}
	return true
}
