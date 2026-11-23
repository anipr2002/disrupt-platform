// Package ovfixture holds no code: its test writes, and then checks, the orientation
// vectors fixture that Disrupt's two readers of orientation vectors (the Rust machine
// crate and the desktop UI) are tested against, so both agree exactly with RDK, the
// version this module pins, which is the version of viam-server Disrupt runs.
//
// Near straight up or down RDK measures theta as if the longitude were zero and turns
// by the longitude again, so these cases sit at and around the poles, inside and outside
// RDK's pole radius (1 - |oz| <= 1e-4, about 0.81 degrees).
//
// Regenerate after an RDK upgrade with
//
//	UPDATE_FIXTURES=1 go test ./ovfixture
//
// and run both readers' tests again.
package ovfixture

import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"testing"

	"go.viam.com/rdk/spatialmath"
)

const fixture = "../../../apps/desktop/src/lib/scene/fixtures/orientation-vectors.json"

// Vector is an orientation vector, theta in degrees, as protobuf poses carry one.
type Vector struct {
	X  float64 `json:"x"`
	Y  float64 `json:"y"`
	Z  float64 `json:"z"`
	Th float64 `json:"th"`
}

// Quaternion is a turn, as RDK computes it.
type Quaternion struct {
	W float64 `json:"w"`
	X float64 `json:"x"`
	Y float64 `json:"y"`
	Z float64 `json:"z"`
}

// Case is one orientation vector, the turn RDK reads it as, and the orientation vector
// RDK writes that turn back as.
type Case struct {
	Name       string     `json:"name"`
	Vector     Vector     `json:"vector"`
	Quaternion Quaternion `json:"quaternion"`
	Back       Vector     `json:"back"`
}

func cases() []Case {
	var out []Case
	add := func(name string, v Vector) {
		ovd := &spatialmath.OrientationVectorDegrees{OX: v.X, OY: v.Y, OZ: v.Z, Theta: v.Th}
		q := ovd.Quaternion()
		back := spatialmath.QuatToOVD(q)
		out = append(out, Case{
			Name:       name,
			Vector:     v,
			Quaternion: Quaternion{W: q.Real, X: q.Imag, Y: q.Jmag, Z: q.Kmag},
			Back:       Vector{X: back.OX, Y: back.OY, Z: back.OZ, Th: back.Theta},
		})
	}
	// Degrees from the pole: on it, inside RDK's pole radius, at its edge (acos(0.9999)
	// is 0.8103 degrees) and outside it.
	fromPole := []float64{0, 0.1, 0.5, 0.81, 0.8103, 0.811, 1, 5}
	longitudes := []float64{0, 30, 135, -100}
	thetas := []float64{0, 90, 180, -45}
	for _, pole := range []float64{1, -1} {
		for _, off := range fromPole {
			for _, lon := range longitudes {
				if off == 0 && lon != 0 {
					continue
				}
				for _, th := range thetas {
					a := off * math.Pi / 180
					l := lon * math.Pi / 180
					v := Vector{
						X:  math.Sin(a) * math.Cos(l),
						Y:  math.Sin(a) * math.Sin(l),
						Z:  pole * math.Cos(a),
						Th: th,
					}
					add(fmt.Sprintf("%+.0fz off %g° at longitude %g°, theta %g°", pole, off, lon, th), v)
				}
			}
		}
	}
	// Not of unit length, as configuration files often write them.
	add("down and a little along x, not unit", Vector{X: 0.01, Y: 0, Z: -1, Th: 90})
	add("up and a little along -y, not unit", Vector{X: 0, Y: -0.02, Z: 2.5, Th: 30})
	add("down and a little along x and y, not unit", Vector{X: 0.003, Y: 0.004, Z: -0.5, Th: 0})
	add("of no length", Vector{X: 0, Y: 0, Z: 0, Th: 30})
	return out
}

func encode(t *testing.T) []byte {
	t.Helper()
	b, err := json.MarshalIndent(cases(), "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	return append(b, '\n')
}

func TestFixtureShouldHoldWhatRDKComputes(t *testing.T) {
	want := encode(t)
	if os.Getenv("UPDATE_FIXTURES") != "" {
		if err := os.WriteFile(fixture, want, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	got, err := os.ReadFile(fixture)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, want) {
		t.Fatalf("%s is not what this RDK computes; regenerate it with UPDATE_FIXTURES=1 go test ./ovfixture", fixture)
	}
}
