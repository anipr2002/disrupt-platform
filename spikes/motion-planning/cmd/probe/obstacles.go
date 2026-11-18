package main

import (
	"context"
	"fmt"
	"math"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
)

type pathCheck struct {
	TookMS    float64 `json:"took_ms"`
	Steps     int     `json:"steps"`
	EndPathMM float64 `json:"end_path_mm"`
	// Over the joint-space path between steps, 20 points per segment.
	ClearanceMM float64 `json:"least_clearance_mm"`
	Touches     bool    `json:"touches_obstacle"`
	Error       string  `json:"error,omitempty"`
}

type obstaclesOut struct {
	Load        string      `json:"load"`
	Start       pose        `json:"start"`
	Goal        pose        `json:"goal"`
	Box         pose        `json:"box_centre"`
	BoxMM       r3.Vector   `json:"box_dims_mm"`
	Free        pathCheck   `json:"free_path_against_box"`
	WithBox     []pathCheck `json:"plans_with_box"`
	Plan        stats       `json:"plan_with_box"`
	MoveWithBox pathCheck   `json:"move_with_box"`
	GoalInside  pathCheck   `json:"goal_inside_a_box"`
	StartInside pathCheck   `json:"start_inside_a_box"`
	Walled      pathCheck   `json:"goal_walled_off"`
	// A box the arm already touches where it starts, that also lies across the
	// middle of the free path.
	Reaching    pathCheck `json:"box_touching_start_and_across_path"`
	ReachingBox pose      `json:"box_touching_start_centre"`
	ReachingMM  r3.Vector `json:"box_touching_start_dims_mm"`
	LoadAfter   string    `json:"load_after"`
}

// runObstacles puts a box where the free path goes, and asks again.
func runObstacles(ctx context.Context, addr string, runs int) (any, error) {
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
	if err := putArm(ctx, a, j0); err != nil {
		return nil, err
	}
	model, err := a.Kinematics(ctx)
	if err != nil {
		return nil, err
	}
	start, _ := model.Transform(j0)
	goalPose, err := model.Transform(add(j0, []float64{1.2, 0, 0, 0, 0, 0}))
	if err != nil {
		return nil, err
	}
	goal := referenceframe.NewPoseInFrame(referenceframe.World, goalPose)
	out := &obstaclesOut{Load: load(), Start: poseOf(start), Goal: poseOf(goalPose)}

	free, err := plan(ctx, ms, "arm", "arm", goal, nil, nil)
	if err != nil {
		return nil, err
	}
	path := dense(free.Steps, 20)
	mid, _ := model.Transform(path[len(path)/2])
	dims := r3.Vector{X: 150, Y: 150, Z: 150}
	box, err := spatialmath.NewBox(spatialmath.NewPoseFromPoint(mid.Point()), dims, "obstacle")
	if err != nil {
		return nil, err
	}
	out.Box, out.BoxMM = poseOf(box.Pose()), dims
	out.Free = check(model, free, box)

	world := func(gs ...spatialmath.Geometry) *referenceframe.WorldState {
		ws, err := referenceframe.NewWorldState([]*referenceframe.GeometriesInFrame{
			referenceframe.NewGeometriesInFrame(referenceframe.World, gs),
		}, nil)
		if err != nil {
			// A world state the SDK refuses must not quietly become no world state.
			panic(err)
		}
		return ws
	}
	ws := world(box)
	var took []float64
	for i := 0; i < runs; i++ {
		if err := putArm(ctx, a, j0); err != nil {
			return nil, err
		}
		p, err := plan(ctx, ms, "arm", "arm", goal, ws, nil)
		c := pathCheck{Error: errText(err)}
		if err == nil {
			c = check(model, p, box)
			took = append(took, p.Took)
		} else if p != nil {
			c.TookMS = p.Took
		}
		out.WithBox = append(out.WithBox, c)
	}
	out.Plan = summarise(took)

	// Move plans and runs; the fake arm reaches each step at once. Its plan is not
	// returned, so only the time and the outcome are kept.
	if err := putArm(ctx, a, j0); err != nil {
		return nil, err
	}
	t := time.Now()
	_, err = ms.Move(ctx, motion.MoveReq{ComponentName: "arm", Destination: goal, WorldState: ws})
	out.MoveWithBox = pathCheck{TookMS: millis(time.Since(t)), Error: errText(err)}
	if err == nil {
		q, _ := a.JointPositions(ctx, nil)
		end, _ := model.Transform(q)
		out.MoveWithBox.EndPathMM = end.Point().Sub(goalPose.Point()).Norm()
	}

	attempt := func(g spatialmath.Geometry) pathCheck {
		if err := putArm(ctx, a, j0); err != nil {
			return pathCheck{Error: err.Error()}
		}
		p, err := plan(ctx, ms, "arm", "arm", goal, world(g), nil)
		if err != nil {
			c := pathCheck{Error: err.Error()}
			if p != nil {
				c.TookMS = p.Took
			}
			return c
		}
		return check(model, p, g)
	}
	inGoal, _ := spatialmath.NewBox(spatialmath.NewPoseFromPoint(goalPose.Point()), r3.Vector{X: 100, Y: 100, Z: 100}, "around the goal")
	out.GoalInside = attempt(inGoal)
	inStart, _ := spatialmath.NewBox(spatialmath.NewPoseFromPoint(start.Point()), r3.Vector{X: 100, Y: 100, Z: 100}, "around the start")
	out.StartInside = attempt(inStart)
	// A hollow shell around the goal: six walls 20 mm thick, 120 mm clear inside,
	// so the goal itself is free but nothing can reach it.
	var walls []spatialmath.Geometry
	g := goalPose.Point()
	for _, d := range []r3.Vector{{X: 1}, {X: -1}, {Y: 1}, {Y: -1}, {Z: 1}, {Z: -1}} {
		size := r3.Vector{X: 160, Y: 160, Z: 160}
		switch {
		case d.X != 0:
			size.X = 20
		case d.Y != 0:
			size.Y = 20
		default:
			size.Z = 20
		}
		w, _ := spatialmath.NewBox(spatialmath.NewPoseFromPoint(g.Add(d.Mul(70))), size, fmt.Sprintf("wall %v", d))
		walls = append(walls, w)
	}
	if err := putArm(ctx, a, j0); err != nil {
		return nil, err
	}
	p, err := plan(ctx, ms, "arm", "arm", goal, world(walls...), nil)
	out.Walled = pathCheck{Error: errText(err)}
	if err == nil {
		out.Walled = check(model, p, walls[0])
		for _, w := range walls[1:] {
			c := check(model, p, w)
			if c.ClearanceMM < out.Walled.ClearanceMM {
				out.Walled.ClearanceMM = c.ClearanceMM
			}
			out.Walled.Touches = out.Walled.Touches || c.Touches
		}
	} else if p != nil {
		out.Walled.TookMS = p.Took
	}

	lo := r3.Vector{X: math.Min(start.Point().X, mid.Point().X), Y: math.Min(start.Point().Y, mid.Point().Y), Z: math.Min(start.Point().Z, mid.Point().Z)}
	hi := r3.Vector{X: math.Max(start.Point().X, mid.Point().X), Y: math.Max(start.Point().Y, mid.Point().Y), Z: math.Max(start.Point().Z, mid.Point().Z)}
	reachDims := hi.Sub(lo).Add(r3.Vector{X: 150, Y: 150, Z: 150})
	reach, _ := spatialmath.NewBox(spatialmath.NewPoseFromPoint(lo.Add(hi).Mul(0.5)), reachDims, "touching the start")
	out.ReachingBox, out.ReachingMM = poseOf(reach.Pose()), reachDims
	out.Reaching = attempt(reach)
	out.LoadAfter = load()
	return out, nil
}

func check(model referenceframe.Model, p *planned, obstacle spatialmath.Geometry) pathCheck {
	path := dense(p.Steps, 20)
	c := pathCheck{TookMS: p.Took, Steps: len(p.Steps)}
	c.EndPathMM, _ = pathLength(model, path)
	var err error
	c.ClearanceMM, c.Touches, err = clearance(model, path, obstacle)
	if err != nil {
		c.Error = err.Error()
	}
	return c
}
