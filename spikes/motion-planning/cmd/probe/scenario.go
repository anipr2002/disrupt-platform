package main

import (
	"context"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"strings"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
)

// A case is a set of boxes put in the arm's way, read from a JSON file so that more
// can be tried without building again. Each box is either at a named point (where the
// arm's end is at the start, at the goal, or halfway along the free path) plus an
// offset, or spans two named points with some padding.
type obstacleCase struct {
	Name     string    `json:"name"`
	GoalTurn []float64 `json:"goal_turn"`
	Runs     int       `json:"runs"`
	Boxes    []struct {
		Label  string     `json:"label"`
		At     string     `json:"at"`
		Offset [3]float64 `json:"offset"`
		Dims   [3]float64 `json:"dims"`
		Span   [2]string  `json:"span"`
		Pad    float64    `json:"pad"`
	} `json:"boxes"`
}

type perBox struct {
	Label        string  `json:"label"`
	ClearanceMM  float64 `json:"least_clearance_mm"`
	AtStartMM    float64 `json:"clearance_at_start_mm"`
	TouchedLinks []touch `json:"links_inside,omitempty"`
}

type touch struct {
	Link  string  `json:"link"`
	Depth float64 `json:"deepest_mm"`
	// Where along the path it is inside, as fractions of the path's points.
	From float64 `json:"from"`
	To   float64 `json:"to"`
}

type caseRun struct {
	TookMS float64  `json:"took_ms"`
	Steps  int      `json:"steps"`
	Error  string   `json:"error,omitempty"`
	Boxes  []perBox `json:"boxes,omitempty"`
}

type caseOut struct {
	Name  string    `json:"name"`
	Load  string    `json:"load"`
	Runs  []caseRun `json:"runs"`
	Plan  stats     `json:"plan"`
	After string    `json:"load_after"`
}

func runCases(ctx context.Context, addr string, files []string) (any, error) {
	rc, err := connectNoSession(ctx, addr)
	if err != nil {
		return nil, err
	}
	defer rc.Close(ctx)
	ms, err := motion.FromProvider(rc, motionName)
	if err != nil {
		return nil, err
	}
	a, err := arm.FromProvider(rc, "arm")
	if err != nil {
		return nil, err
	}
	model, err := a.Kinematics(ctx)
	if err != nil {
		return nil, err
	}
	var outs []caseOut
	for _, f := range files {
		b, err := os.ReadFile(f)
		if err != nil {
			return nil, err
		}
		var c obstacleCase
		if err := json.Unmarshal(b, &c); err != nil {
			return nil, fmt.Errorf("%s: %w", f, err)
		}
		logf("case: %s", c.Name)
		if c.Runs == 0 {
			c.Runs = 3
		}
		if err := putArm(ctx, a, j0); err != nil {
			return nil, err
		}
		start, _ := model.Transform(j0)
		goalPose, err := model.Transform(add(j0, c.GoalTurn))
		if err != nil {
			return nil, err
		}
		goal := referenceframe.NewPoseInFrame(referenceframe.World, goalPose)
		free, err := plan(ctx, ms, "arm", "arm", goal, nil, nil)
		if err != nil {
			return nil, fmt.Errorf("free plan: %w", err)
		}
		fp := dense(free.Steps, 20)
		mid, _ := model.Transform(fp[len(fp)/2])
		points := map[string]r3.Vector{"start": start.Point(), "goal": goalPose.Point(), "mid": mid.Point()}

		var boxes []spatialmath.Geometry
		for _, bx := range c.Boxes {
			var g spatialmath.Geometry
			if bx.Span[0] != "" {
				p, q := points[bx.Span[0]], points[bx.Span[1]]
				lo := r3.Vector{X: math.Min(p.X, q.X), Y: math.Min(p.Y, q.Y), Z: math.Min(p.Z, q.Z)}
				hi := r3.Vector{X: math.Max(p.X, q.X), Y: math.Max(p.Y, q.Y), Z: math.Max(p.Z, q.Z)}
				pad := r3.Vector{X: bx.Pad, Y: bx.Pad, Z: bx.Pad}
				g, err = spatialmath.NewBox(spatialmath.NewPoseFromPoint(lo.Add(hi).Mul(0.5)), hi.Sub(lo).Add(pad), bx.Label)
			} else {
				p, ok := points[bx.At]
				if !ok {
					return nil, fmt.Errorf("%s: no point called %q", f, bx.At)
				}
				centre := p.Add(r3.Vector{X: bx.Offset[0], Y: bx.Offset[1], Z: bx.Offset[2]})
				g, err = spatialmath.NewBox(spatialmath.NewPoseFromPoint(centre),
					r3.Vector{X: bx.Dims[0], Y: bx.Dims[1], Z: bx.Dims[2]}, bx.Label)
			}
			if err != nil {
				return nil, err
			}
			boxes = append(boxes, g)
		}
		// The Go SDK refuses obstacles that share a label before sending anything.
		// Another client may not, so a shared label is sent past it: each box gets a
		// label of its own here, put back to the shared one in the request itself.
		seen := map[string]int{}
		var swaps [][2]string
		for i, g := range boxes {
			seen[g.Label()]++
			if seen[g.Label()] > 1 || countLabel(boxes, g.Label()) > 1 {
				tmp := fmt.Sprintf("dup-%d-%s", i, g.Label())
				swaps = append(swaps, [2]string{tmp, g.Label()})
				g.SetLabel(tmp)
			}
		}
		rewriteRequest = nil
		if len(swaps) > 0 {
			rewriteRequest = func(s string) string {
				for _, sw := range swaps {
					s = strings.ReplaceAll(s, `"`+sw[0]+`"`, `"`+sw[1]+`"`)
				}
				return s
			}
		}
		ws, err := referenceframe.NewWorldState([]*referenceframe.GeometriesInFrame{
			referenceframe.NewGeometriesInFrame(referenceframe.World, boxes),
		}, nil)
		if err != nil {
			return nil, err
		}
		out := caseOut{Name: c.Name, Load: load()}
		var took []float64
		for i := 0; i < c.Runs; i++ {
			if err := putArm(ctx, a, j0); err != nil {
				return nil, err
			}
			p, err := plan(ctx, ms, "arm", "arm", goal, ws, nil)
			r := caseRun{Error: errText(err)}
			if p != nil {
				r.TookMS = p.Took
			}
			if err == nil {
				took = append(took, p.Took)
				r.Steps = len(p.Steps)
				r.Boxes, err = inside(model, dense(p.Steps, 20), boxes)
				if err != nil {
					return nil, err
				}
			}
			out.Runs = append(out.Runs, r)
		}
		out.Plan, out.After = summarise(took), load()
		outs = append(outs, out)
	}
	return outs, nil
}

// inside says, for each box, how close the arm comes, how close it is at the start,
// and which of its links go inside the box, how deep and where along the path.
func inside(model referenceframe.Model, path [][]float64, boxes []spatialmath.Geometry) ([]perBox, error) {
	var out []perBox
	for bi, box := range boxes {
		pb := perBox{Label: fmt.Sprintf("%d:%s", bi, box.Label()), ClearanceMM: math.Inf(1), AtStartMM: math.Inf(1)}
		links := map[string]*touch{}
		var order []string
		for i, q := range path {
			gif, err := model.Geometries(q)
			if err != nil {
				return nil, err
			}
			for _, g := range gif.Geometries() {
				d, err := g.DistanceFrom(box)
				if err != nil {
					return nil, err
				}
				pb.ClearanceMM = math.Min(pb.ClearanceMM, d)
				if i == 0 {
					pb.AtStartMM = math.Min(pb.AtStartMM, d)
				}
				if d < 0 {
					f := float64(i) / float64(len(path)-1)
					t, ok := links[g.Label()]
					if !ok {
						t = &touch{Link: g.Label(), From: f}
						links[g.Label()] = t
						order = append(order, g.Label())
					}
					t.Depth = math.Max(t.Depth, -d)
					t.To = f
				}
			}
		}
		for _, l := range order {
			pb.TouchedLinks = append(pb.TouchedLinks, *links[l])
		}
		out = append(out, pb)
	}
	return out, nil
}

func countLabel(gs []spatialmath.Geometry, label string) int {
	n := 0
	for _, g := range gs {
		if g.Label() == label {
			n++
		}
	}
	return n
}
