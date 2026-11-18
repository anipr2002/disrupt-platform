package main

import (
	"context"
	"math"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/motionplan"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
)

type constraintRun struct {
	Name     string   `json:"name"`
	Plan     stats    `json:"plan"`
	Failures []string `json:"failures,omitempty"`
	Steps    []int    `json:"steps_per_plan"`
	// The worst over every plan: at the planned steps, and over the joint-space path
	// between them (20 points per segment), which is what the arm follows.
	LineAtStepsMM    float64 `json:"max_off_line_at_steps_mm"`
	LineBetweenMM    float64 `json:"max_off_line_between_steps_mm"`
	TurnAtStepsDeg   float64 `json:"max_turn_at_steps_deg"`
	TurnBetweenDeg   float64 `json:"max_turn_between_steps_deg"`
	EndPathMM        stats   `json:"end_path_mm"`
	StraightMM       float64 `json:"straight_line_mm"`
	Load             string  `json:"load"`
	FinalEndErrorMM  float64 `json:"max_final_end_error_mm"`
	FinalEndErrorDeg float64 `json:"max_final_end_error_deg"`
}

// runConstraints asks for the same straight move under each kind of constraint and
// measures how straight and how level the end stays.
func runConstraints(ctx context.Context, addr string, runs int) (any, error) {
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
	goalPose := spatialmath.NewPose(start.Point().Add(r3.Vector{X: 200, Y: 200, Z: -100}), start.Orientation())
	goal := referenceframe.NewPoseInFrame(referenceframe.World, goalPose)

	cases := []struct {
		name string
		c    *motionplan.Constraints
	}{
		{"none", nil},
		{"linear: 1 mm, 2 degrees", &motionplan.Constraints{LinearConstraint: []motionplan.LinearConstraint{{LineToleranceMm: 1, OrientationToleranceDegs: 2}}}},
		{"linear: 10 mm, 10 degrees", &motionplan.Constraints{LinearConstraint: []motionplan.LinearConstraint{{LineToleranceMm: 10, OrientationToleranceDegs: 10}}}},
		{"orientation: 2 degrees", &motionplan.Constraints{OrientationConstraint: []motionplan.OrientationConstraint{{OrientationToleranceDegs: 2}}}},
		{"pseudolinear: factor 0.1, 0.1", &motionplan.Constraints{PseudolinearConstraint: []motionplan.PseudolinearConstraint{{LineToleranceFactor: 0.1, OrientationToleranceFactor: 0.1}}}},
	}
	var out []constraintRun
	for _, k := range cases {
		logf("constraints: %s", k.name)
		run := constraintRun{Name: k.name, Load: load(), StraightMM: goalPose.Point().Sub(start.Point()).Norm()}
		var took, lengths []float64
		for i := 0; i < runs; i++ {
			if err := putArm(ctx, a, j0); err != nil {
				return nil, err
			}
			p, err := plan(ctx, ms, "arm", "arm", goal, nil, k.c)
			if err != nil {
				run.Failures = append(run.Failures, err.Error())
				continue
			}
			took = append(took, p.Took)
			run.Steps = append(run.Steps, len(p.Steps))
			measure := func(qs [][]float64) (float64, float64) {
				line, turn := 0.0, 0.0
				for _, q := range qs {
					e, _ := model.Transform(q)
					line = math.Max(line, fromLine(e.Point(), start.Point(), goalPose.Point()))
					turn = math.Max(turn, degreesBetween(start.Orientation(), e.Orientation()))
				}
				return line, turn
			}
			l, t := measure(p.Steps)
			run.LineAtStepsMM, run.TurnAtStepsDeg = math.Max(run.LineAtStepsMM, l), math.Max(run.TurnAtStepsDeg, t)
			path := dense(p.Steps, 20)
			l, t = measure(path)
			run.LineBetweenMM, run.TurnBetweenDeg = math.Max(run.LineBetweenMM, l), math.Max(run.TurnBetweenDeg, t)
			length, _ := pathLength(model, path)
			lengths = append(lengths, length)
			end, _ := model.Transform(p.Steps[len(p.Steps)-1])
			run.FinalEndErrorMM = math.Max(run.FinalEndErrorMM, end.Point().Sub(goalPose.Point()).Norm())
			run.FinalEndErrorDeg = math.Max(run.FinalEndErrorDeg, degreesBetween(end.Orientation(), goalPose.Orientation()))
		}
		run.Plan, run.EndPathMM = summarise(took), summarise(lengths)
		out = append(out, run)
	}
	return map[string]any{"start": poseOf(start), "goal": poseOf(goalPose), "cases": out}, nil
}
