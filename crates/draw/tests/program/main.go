// Command draw-program draws with Viam's own visualizer client, as a program written for
// Viam's visualizer does. The Scene's tests run it against this app's listener, which
// they point it at with DRAW_SERVICE_PORT, as a person would move the visualizer.
//
//	draw-program [-parent arm1] [-points 1000] [-chunk 0] what...
//
// Each what is box, cloud, line or clear. It prints each id it is given, one a line, as
// "<what> <id in hex>", and on a failure prints the client's error and exits 1.
package main

import (
	"encoding/hex"
	"flag"
	"fmt"
	"image/color"
	"math"
	"os"

	"github.com/golang/geo/r3"
	"github.com/viamrobotics/visualization/client/api"
	"github.com/viamrobotics/visualization/draw"
	"go.viam.com/rdk/pointcloud"
	"go.viam.com/rdk/spatialmath"
)

func main() {
	parent := flag.String("parent", "", "the frame to draw in; the world when empty")
	points := flag.Int("points", 1000, "how many points the cloud has")
	chunk := flag.Int("chunk", 0, "send the cloud in chunks of this many points; 0 sends it whole")
	flag.Parse()
	for _, what := range flag.Args() {
		id, err := drawOne(what, *parent, *points, *chunk)
		if err != nil {
			fmt.Println("error", what, err)
			os.Exit(1)
		}
		fmt.Println(what, hex.EncodeToString(id))
	}
}

func drawOne(what, parent string, points, chunk int) ([]byte, error) {
	switch what {
	case "box":
		// 200 by 100 by 50 mm, centred 50 mm above a point 100 mm along x.
		box, err := spatialmath.NewBox(
			spatialmath.NewPoseFromPoint(r3.Vector{X: 100, Y: 0, Z: 50}),
			r3.Vector{X: 200, Y: 100, Z: 50},
			"bench box",
		)
		if err != nil {
			return nil, err
		}
		return api.DrawGeometry(api.DrawGeometryOptions{
			Name:     "bench box",
			Parent:   parent,
			Geometry: box,
			Color:    draw.ColorFromRGB(255, 0, 255),
		})
	case "cloud":
		// A square sheet of points 500 mm across, 300 mm above its frame, in one colour.
		cloud := pointcloud.NewBasicEmpty()
		side := int(math.Ceil(math.Sqrt(float64(points))))
		for i := 0; i < points; i++ {
			at := r3.Vector{
				X: float64(i%side) * 500 / float64(side),
				Y: float64(i/side) * 500 / float64(side),
				Z: 300,
			}
			if err := cloud.Set(at, pointcloud.NewColoredData(color.NRGBA{G: 255, B: 255, A: 255})); err != nil {
				return nil, err
			}
		}
		return api.DrawPointCloud(api.DrawPointCloudOptions{
			Name:       "sheet",
			Parent:     parent,
			PointCloud: cloud,
			ChunkSize:  chunk,
		})
	case "line":
		return api.DrawLine(api.DrawLineOptions{
			Name:      "path",
			Parent:    parent,
			Positions: []r3.Vector{{X: 0, Y: 0, Z: 0}, {X: 100, Y: 100, Z: 0}, {X: 200, Y: 0, Z: 100}},
			Colors:    []draw.Color{draw.ColorFromRGB(255, 128, 0)},
		})
	case "clear":
		_, err := api.RemoveAll()
		return nil, err
	default:
		return nil, fmt.Errorf("%q is not one of box, cloud, line, clear", what)
	}
}
