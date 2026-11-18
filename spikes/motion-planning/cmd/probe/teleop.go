package main

import (
	"context"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
	"google.golang.org/protobuf/encoding/protojson"
)

type teleopOut struct {
	Load string `json:"load"`
	// Times are from StopAll, in ms.
	StopAllTookMS    float64  `json:"stopall_took_ms"`
	StillAfterStopMS float64  `json:"last_moved_after_stopall_ms"`
	MovedAgainAlone  bool     `json:"moved_again_with_no_new_command"`
	MovedOnNextMove  bool     `json:"moved_on_the_next_teleop_move"`
	StatusAfterStop  any      `json:"status_after_stopall"`
	StoppedByTeleop  bool     `json:"next_move_refused_after_teleop_stop"`
	TeleopStopError  string   `json:"teleop_stop_error,omitempty"`
	AfterStopError   string   `json:"teleop_move_after_teleop_stop,omitempty"`
	Events           []timed  `json:"arm_events"`
	Notes            []string `json:"notes"`
}

// runTeleop drives the slow arm through the motion service's teleop pipeline, presses
// StopAll part-way, and watches whether anything moves the arm again.
func runTeleop(ctx context.Context, addr string) (any, error) {
	rc, err := connect(ctx, addr)
	if err != nil {
		return nil, err
	}
	defer rc.Close(ctx)
	ms, err := motion.FromProvider(rc, motionName)
	if err != nil {
		return nil, err
	}
	const name = "slow-stop"
	a, err := arm.FromProvider(rc, name)
	if err != nil {
		return nil, err
	}
	if err := setArm(ctx, a, j0); err != nil {
		return nil, err
	}
	model, err := a.Kinematics(ctx)
	if err != nil {
		return nil, err
	}
	base := spatialmath.NewPoseFromPoint(r3.Vector{X: armAt[name]})
	poseAt := func(q []float64) *referenceframe.PoseInFrame {
		p, _ := model.Transform(q)
		return referenceframe.NewPoseInFrame(referenceframe.World, spatialmath.Compose(base, p))
	}
	out := &teleopOut{Load: load()}

	start, _ := moveRequestJSON(name, poseAt(j0), nil, nil, nil)
	if _, err := ms.DoCommand(ctx, map[string]any{"teleop_start": start}); err != nil {
		return nil, err
	}
	defer func() { _, _ = ms.DoCommand(context.Background(), map[string]any{"teleop_stop": true}) }()
	send := func(q []float64) error {
		b, err := protojson.Marshal(referenceframe.PoseInFrameToProtobuf(poseAt(q)))
		if err != nil {
			return err
		}
		_, err = ms.DoCommand(ctx, map[string]any{"teleop_move": string(b), "component_name": name})
		return err
	}
	if err := send(add(j0, []float64{1.6, 0, 0, 0, 0, 0})); err != nil {
		return nil, err
	}
	joints := func() []float64 { q, _ := a.JointPositions(ctx, nil); return q }
	moving := func(since []float64, within time.Duration) bool {
		end := time.Now().Add(within)
		for time.Now().Before(end) {
			if maxDiff(joints(), since) > 1e-6 {
				return true
			}
			time.Sleep(10 * time.Millisecond)
		}
		return false
	}
	if !moving(j0, 30*time.Second) {
		out.Notes = append(out.Notes, "the arm never moved under teleop")
		return out, nil
	}
	time.Sleep(800 * time.Millisecond)

	acted := time.Now()
	err = rc.StopAll(ctx, nil)
	out.StopAllTookMS = millis(time.Since(acted))
	if err != nil {
		out.Notes = append(out.Notes, "stopall: "+err.Error())
	}
	last, lastChange := joints(), time.Now()
	for time.Since(acted) < 4*time.Second {
		q := joints()
		if maxDiff(q, last) > 1e-9 {
			last, lastChange = q, time.Now()
		}
		time.Sleep(10 * time.Millisecond)
	}
	out.StillAfterStopMS = millis(lastChange.Sub(acted))
	out.MovedAgainAlone = lastChange.Sub(acted) > 200*time.Millisecond
	if st, err := ms.DoCommand(ctx, map[string]any{"teleop_status": true}); err == nil {
		out.StatusAfterStop = st["teleop_status"]
	}

	// The pipeline is still there: does the next teleop_move move the arm?
	here := joints()
	if err := send(add(j0, []float64{-0.6, 0, 0, 0, 0, 0})); err != nil {
		out.Notes = append(out.Notes, "teleop_move after stopall: "+err.Error())
	}
	out.MovedOnNextMove = moving(here, 5*time.Second)
	if _, err := ms.DoCommand(ctx, map[string]any{"teleop_stop": true}); err != nil {
		out.TeleopStopError = err.Error()
	}
	_ = a.Stop(ctx, nil)
	err = send(add(j0, []float64{0.6, 0, 0, 0, 0, 0}))
	out.AfterStopError = errText(err)
	out.StoppedByTeleop = err != nil

	resp, err := a.DoCommand(ctx, map[string]any{"events": true})
	if err == nil {
		for _, e := range resp["events"].([]any) {
			m := e.(map[string]any)
			at := time.Unix(0, int64(m["at"].(float64)))
			out.Events = append(out.Events, timed{millis(at.Sub(acted)), m["what"].(string)})
		}
	}
	return out, nil
}
