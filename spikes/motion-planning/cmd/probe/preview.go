package main

import (
	"context"
	"math"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
)

// The slow arms on the stop machine stand this far apart along x, in mm, so none is
// in another's way. See ../../machines/stop.json.
var armAt = map[string]float64{"slow-stop": 0, "slow-return": 2000, "slow-ignore": 4000, "quick": 6000}

func slowArms() []string { return []string{"slow-stop", "slow-return", "slow-ignore", "quick"} }

type executed struct {
	TookMS float64 `json:"took_ms"`
	Error  string  `json:"error,omitempty"`
	// What each arm on the machine was handed while the plan ran: one list of
	// positions per call.
	CallsPerArm map[string]int `json:"calls_per_arm"`
	Received    [][]float64    `json:"received_by_moved_arm,omitempty"`
	Identical   bool           `json:"identical_to_preview"`
	MaxDiff     float64        `json:"max_input_difference"`
	FinalDiff   float64        `json:"final_joints_minus_last_step"`
}

type previewOut struct {
	Load        string      `json:"load"`
	Goal        pose        `json:"goal"`
	PlanTookMS  float64     `json:"plan_took_ms"`
	Frames      []string    `json:"frames_with_input_count"`
	Steps       [][]float64 `json:"previewed_steps"`
	EndPoses    []pose      `json:"previewed_end_poses_world"`
	Execute     executed    `json:"execute_with_start_check"`
	Direct      executed    `json:"arm_move_through_joint_positions"`
	StaleCheck  executed    `json:"execute_after_arm_moved_with_check"`
	StaleNo     executed    `json:"execute_after_arm_moved_without_check"`
	Replans     []replanned `json:"same_goal_planned_again"`
	OtherArmsAt [][]float64 `json:"other_arms_inputs_in_plan_step0,omitempty"`
	Notes       []string    `json:"notes"`
}

type replanned struct {
	Steps       int     `json:"steps"`
	SameAsFirst bool    `json:"same_as_first"`
	MaxDiff     float64 `json:"max_input_difference_from_first,omitempty"`
	TookMS      float64 `json:"took_ms"`
}

func setArm(ctx context.Context, a arm.Arm, q []float64) error {
	l := make([]any, len(q))
	for i, v := range q {
		l[i] = v
	}
	_, err := a.DoCommand(ctx, map[string]any{"set": l, "clear": true})
	return err
}

func callsOf(ctx context.Context, a arm.Arm) ([][][]float64, error) {
	resp, err := a.DoCommand(ctx, map[string]any{"calls": true})
	if err != nil {
		return nil, err
	}
	var out [][][]float64
	for _, c := range resp["calls"].([]any) {
		var steps [][]float64
		for _, s := range c.([]any) {
			var q []float64
			for _, v := range s.([]any) {
				q = append(q, v.(float64))
			}
			steps = append(steps, q)
		}
		out = append(out, steps)
	}
	return out, nil
}

func compare(a, b [][]float64) (bool, float64) {
	if len(a) != len(b) {
		return false, math.Inf(1)
	}
	same, worst := true, 0.0
	for i := range a {
		if len(a[i]) != len(b[i]) {
			return false, math.Inf(1)
		}
		for j := range a[i] {
			if a[i][j] != b[i][j] {
				same = false
			}
			worst = math.Max(worst, math.Abs(a[i][j]-b[i][j]))
		}
	}
	return same, worst
}

// runPreview plans a move without running it, then runs exactly that plan, and
// checks what the arm was handed against what was previewed.
func runPreview(ctx context.Context, addr string) (any, error) {
	rc, err := connectNoSession(ctx, addr)
	if err != nil {
		return nil, err
	}
	defer rc.Close(ctx)
	ms, err := motion.FromProvider(rc, motionName)
	if err != nil {
		return nil, err
	}
	arms := map[string]arm.Arm{}
	for _, n := range slowArms() {
		if arms[n], err = arm.FromProvider(rc, n); err != nil {
			return nil, err
		}
		if err := setArm(ctx, arms[n], j0); err != nil {
			return nil, err
		}
	}
	a := arms["quick"]
	model, err := a.Kinematics(ctx)
	if err != nil {
		return nil, err
	}
	base := spatialmath.NewPoseFromPoint(r3.Vector{X: armAt["quick"]})
	local, err := model.Transform(add(j0, []float64{0.8, 0.2, -0.2, 0, 0, 0}))
	if err != nil {
		return nil, err
	}
	goalPose := spatialmath.Compose(base, local)
	goal := referenceframe.NewPoseInFrame(referenceframe.World, goalPose)
	out := &previewOut{Load: load(), Goal: poseOf(goalPose)}

	p, err := plan(ctx, ms, "quick", "quick", goal, nil, nil)
	if err != nil {
		return nil, err
	}
	out.PlanTookMS, out.Frames, out.Steps = p.Took, p.Frames, p.Steps
	for _, q := range p.Steps {
		e, _ := model.Transform(q)
		out.EndPoses = append(out.EndPoses, poseOf(spatialmath.Compose(base, e)))
	}
	for _, n := range []string{"slow-stop", "slow-return", "slow-ignore"} {
		if s, _, err := stepsOf(p.Raw, n); err == nil && len(s) > 0 {
			out.OtherArmsAt = append(out.OtherArmsAt, s[0])
		}
	}

	run := func(do func() error) executed {
		for _, n := range slowArms() {
			_, _ = arms[n].DoCommand(ctx, map[string]any{"clear": true})
		}
		t := time.Now()
		err := do()
		e := executed{TookMS: millis(time.Since(t)), Error: errText(err), CallsPerArm: map[string]int{}}
		for _, n := range slowArms() {
			calls, _ := callsOf(ctx, arms[n])
			e.CallsPerArm[n] = len(calls)
			if n == "quick" && len(calls) > 0 {
				e.Received = calls[len(calls)-1]
				e.Identical, e.MaxDiff = compare(e.Received, p.Steps)
			}
		}
		q, _ := a.JointPositions(ctx, nil)
		last := p.Steps[len(p.Steps)-1]
		for i := range q {
			e.FinalDiff = math.Max(e.FinalDiff, math.Abs(q[i]-last[i]))
		}
		return e
	}
	execute := func(check bool) func() error {
		return func() error {
			cmd := map[string]any{"execute": p.Raw}
			if check {
				cmd["executeCheckStart"] = 0.01
			}
			_, err := ms.DoCommand(ctx, cmd)
			return err
		}
	}

	logf("preview: execute the plan")
	for _, n := range slowArms() {
		_ = setArm(ctx, arms[n], j0)
	}
	out.Execute = run(execute(true))

	logf("preview: hand the same steps to the arm itself")
	_ = setArm(ctx, a, j0)
	out.Direct = run(func() error { return a.MoveThroughJointPositions(ctx, p.Steps, nil, nil) })

	moved := add(j0, []float64{0.3, 0, 0, 0, 0, 0})
	logf("preview: execute after the arm was moved, with the start checked")
	_ = setArm(ctx, a, moved)
	out.StaleCheck = run(execute(true))
	logf("preview: execute after the arm was moved, unchecked")
	_ = setArm(ctx, a, moved)
	out.StaleNo = run(execute(false))

	logf("preview: plan the same goal again")
	for i := 0; i < 5; i++ {
		_ = setArm(ctx, a, j0)
		again, err := plan(ctx, ms, "quick", "quick", goal, nil, nil)
		if err != nil {
			continue
		}
		same, diff := compare(again.Steps, p.Steps)
		r := replanned{Steps: len(again.Steps), SameAsFirst: same, TookMS: again.Took}
		if !same && !math.IsInf(diff, 1) {
			r.MaxDiff = diff
		}
		out.Replans = append(out.Replans, r)
	}
	for _, n := range slowArms() {
		_ = setArm(ctx, arms[n], j0)
	}
	return out, nil
}
