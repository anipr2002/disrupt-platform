package main

import (
	"context"
	"encoding/json"
	"os"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
	"google.golang.org/protobuf/encoding/protojson"
)

type goalRun struct {
	Goal       string    `json:"goal"`
	Pose       pose      `json:"pose"`
	Plan       stats     `json:"plan_docommand"`
	Move       stats     `json:"move"`
	Steps      []int     `json:"steps_per_plan"`
	Lengths    []float64 `json:"end_path_mm_per_plan"`
	Failures   []string  `json:"failures,omitempty"`
	LoadBefore string    `json:"load_before"`
	LoadAfter  string    `json:"load_after"`
}

type planOut struct {
	Start       pose              `json:"start"`
	Goals       []goalRun         `json:"goals"`
	Sample      any               `json:"sample_docommand_response"`
	SampleSteps [][]float64       `json:"sample_arm_steps"`
	Frames      []string          `json:"sample_frames_with_input_count"`
	Errors      map[string]string `json:"errors"`
	Kinematics  *kinematicsCheck  `json:"kinematics"`
}

// runPlan times plans for a fake arm with a kinematic model, shows what a plan holds,
// and what the motion service says when a frame or a model is missing.
func runPlan(ctx context.Context, addr string, runs int) (any, error) {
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
	start, err := model.Transform(j0)
	if err != nil {
		return nil, err
	}
	out := &planOut{Start: poseOf(start), Errors: map[string]string{}}

	far, err := model.Transform(add(j0, []float64{1.2, 0.3, -0.3, 0.2, 0, 0}))
	if err != nil {
		return nil, err
	}
	goals := []struct {
		name string
		pose spatialmath.Pose
	}{
		{"near: end moved (150, 150, -100) mm, same orientation", spatialmath.NewPose(start.Point().Add(r3.Vector{X: 150, Y: 150, Z: -100}), start.Orientation())},
		{"far: where joints +[1.2, 0.3, -0.3, 0.2, 0, 0] rad put the end", far},
	}
	for gi, g := range goals {
		logf("plan: %s", g.name)
		run := goalRun{Goal: g.name, Pose: poseOf(g.pose), LoadBefore: load()}
		goal := referenceframe.NewPoseInFrame(referenceframe.World, g.pose)
		var plans, moves []float64
		for i := 0; i < runs; i++ {
			if err := putArm(ctx, a, j0); err != nil {
				return nil, err
			}
			p, err := plan(ctx, ms, "arm", "arm", goal, nil, nil)
			if err != nil {
				run.Failures = append(run.Failures, err.Error())
				continue
			}
			plans = append(plans, p.Took)
			run.Steps = append(run.Steps, len(p.Steps))
			l, _ := pathLength(model, dense(p.Steps, 20))
			run.Lengths = append(run.Lengths, l)
			if gi == 0 && i == 0 {
				out.Sample, out.SampleSteps, out.Frames = p.Raw, p.Steps, p.Frames
			}
		}
		for i := 0; i < runs; i++ {
			if err := putArm(ctx, a, j0); err != nil {
				return nil, err
			}
			t := time.Now()
			_, err := ms.Move(ctx, motion.MoveReq{ComponentName: "arm", Destination: goal})
			if err != nil {
				run.Failures = append(run.Failures, "move: "+err.Error())
				continue
			}
			moves = append(moves, millis(time.Since(t)))
		}
		run.Plan, run.Move = summarise(plans), summarise(moves)
		run.LoadAfter = load()
		out.Goals = append(out.Goals, run)
	}

	near := referenceframe.NewPoseInFrame(referenceframe.World, goals[0].pose)
	try := func(name, component string, goal *referenceframe.PoseInFrame) {
		frame := component
		if component == "gripper" {
			frame = "arm"
		}
		if err := putArm(ctx, a, j0); err != nil {
			out.Errors[name] = "reset: " + err.Error()
			return
		}
		p, err := plan(ctx, ms, frame, component, goal, nil, nil)
		if err != nil {
			out.Errors[name] = err.Error()
			return
		}
		out.Errors[name] = "planned, " + itoa(len(p.Steps)) + " steps"
	}
	try("a fake arm with arm-model but no frame", "arm-noframe", near)
	plainNear := referenceframe.NewPoseInFrame(referenceframe.World,
		spatialmath.NewPoseFromPoint(r3.Vector{X: 3000 + 20, Y: 0, Z: 0}))
	try("a fake arm with a frame but no arm-model, asked to move 20 mm", "plain", plainNear)
	try("a goal 2 m from the arm's base", "arm", referenceframe.NewPoseInFrame(referenceframe.World,
		spatialmath.NewPose(r3.Vector{X: 2000, Y: 0, Z: 300}, start.Orientation())))
	try("the gripper mounted on the arm, to the near goal", "gripper", near)

	logf("kinematics")
	k, m, err := checkKinematics(ctx, addr, "arm", model)
	if err != nil {
		out.Errors["kinematics"] = err.Error()
	} else {
		out.Kinematics = k
		if b, err := (protojson.MarshalOptions{Multiline: true}).Marshal(m); err == nil {
			_ = os.WriteFile("run/ur5e-kinematic-model.json", b, 0o644)
		}
	}
	return out, nil
}

func itoa(n int) string {
	b, _ := json.Marshal(n)
	return string(b)
}
