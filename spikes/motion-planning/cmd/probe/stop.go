package main

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/golang/geo/r3"
	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/robot/client"
	"go.viam.com/rdk/services/motion"
	"go.viam.com/rdk/spatialmath"
)

// stopTurn is how far the base turns in each stop trial: 2.4 rad at the slow arms'
// 0.4 rad/s is a six-second move, if the planner takes the short way.
var stopTurn = []float64{2.4, 0, 0, 0, 0, 0}

// actAfter is how long into a move the trial acts.
const actAfter = 800 * time.Millisecond

type scenario struct{ How, Arm, Action string }

func (s scenario) name() string { return s.How + "/" + s.Arm + "/" + s.Action }

func stopScenarios() []scenario {
	var s []scenario
	for _, a := range []string{"slow-stop", "slow-return", "slow-ignore"} {
		for _, act := range []string{"kill", "freeze", "close", "stopall", "armstop", "stopplan"} {
			s = append(s, scenario{"move", a, act})
		}
		for _, act := range []string{"kill", "freeze", "stopall"} {
			s = append(s, scenario{"execute", a, act}, scenario{"direct", a, act})
		}
	}
	s = append(s,
		scenario{"move-touched", "slow-stop", "freeze"},
		scenario{"move-touched", "slow-ignore", "freeze"},
		scenario{"move", "slow-stop", "none"},
	)
	return s
}

type timed struct {
	AtMS float64 `json:"at_ms"`
	What string  `json:"what"`
}

type trialOut struct {
	Scenario string `json:"scenario"`
	Load     string `json:"load"`
	// Times are from the action, in ms. A negative time came before it.
	MovingFromMS  float64 `json:"moving_from_ms"`
	LastMovedMS   float64 `json:"last_moved_ms"`
	ActionTookMS  float64 `json:"action_took_ms,omitempty"`
	ActionError   string  `json:"action_error,omitempty"`
	ReachedGoal   bool    `json:"reached_goal"`
	EndFromGoalMM float64 `json:"end_from_goal_mm"`
	TurnedRad     float64 `json:"base_turned_rad"`
	PlannedSteps  int     `json:"planned_steps,omitempty"`
	ArmEvents     []timed `json:"arm_events"`
	MoverSaid     []timed `json:"mover_said"`
	ObservedForMS float64 `json:"observed_for_ms"`
	Error         string  `json:"error,omitempty"`
}

// moverPlan is what the parent hands the mover: the goal, and for execute and direct
// the plan to run.
type moverPlan struct {
	Goal  pose        `json:"goal"`
	Raw   any         `json:"raw,omitempty"`
	Steps [][]float64 `json:"steps,omitempty"`
}

// runStop moves a slow arm from another process, acts part-way through the move, and
// watches from here whether and when the arm stops.
func runStop(ctx context.Context, addr, only string, runs int) (any, error) {
	rc, err := connect(ctx, addr)
	if err != nil {
		return nil, err
	}
	defer rc.Close(ctx)
	ms, err := motion.FromProvider(rc, motionName)
	if err != nil {
		return nil, err
	}
	self, err := os.Executable()
	if err != nil {
		return nil, err
	}
	if err := os.MkdirAll("run", 0o755); err != nil {
		return nil, err
	}
	var out []trialOut
	for r := 0; r < runs; r++ {
		for _, sc := range stopScenarios() {
			if only != "" && !strings.Contains(sc.name(), only) {
				continue
			}
			logf("stop: %s (%d of %d)", sc.name(), r+1, runs)
			t, err := trial(ctx, rc, ms, addr, self, sc)
			if err != nil {
				t = trialOut{Scenario: sc.name(), Error: err.Error()}
			}
			out = append(out, t)
		}
	}
	return out, nil
}

func trial(ctx context.Context, rc *client.RobotClient, ms motion.Service, addr, self string, sc scenario) (trialOut, error) {
	out := trialOut{Scenario: sc.name(), Load: load()}
	a, err := arm.FromProvider(rc, sc.Arm)
	if err != nil {
		return out, err
	}
	if err := setArm(ctx, a, j0); err != nil {
		return out, err
	}
	model, err := a.Kinematics(ctx)
	if err != nil {
		return out, err
	}
	base := spatialmath.NewPoseFromPoint(r3.Vector{X: armAt[sc.Arm]})
	local, err := model.Transform(add(j0, stopTurn))
	if err != nil {
		return out, err
	}
	goalPose := spatialmath.Compose(base, local)
	mp := moverPlan{Goal: poseOf(goalPose)}
	if sc.How == "execute" || sc.How == "direct" {
		p, err := plan(ctx, ms, sc.Arm, sc.Arm, referenceframe.NewPoseInFrame(referenceframe.World, goalPose), nil, nil)
		if err != nil {
			return out, fmt.Errorf("plan: %w", err)
		}
		mp.Raw, mp.Steps = p.Raw, p.Steps
		out.PlannedSteps = len(p.Steps)
	}
	file := filepath.Join("run", "mover-plan.json")
	b, _ := json.Marshal(mp)
	if err := os.WriteFile(file, b, 0o644); err != nil {
		return out, err
	}

	child := exec.Command(self, "mover", "-addr", addr, "-how", sc.How, "-arm", sc.Arm, "-plan", file)
	child.Stderr = os.Stderr
	pipe, err := child.StdoutPipe()
	if err != nil {
		return out, err
	}
	if err := child.Start(); err != nil {
		return out, err
	}
	frozen := false
	defer func() {
		_ = child.Process.Kill()
		if frozen {
			_ = child.Process.Signal(syscall.SIGCONT)
		}
		_ = child.Wait()
	}()
	type line struct {
		at   time.Time
		text string
	}
	var mu sync.Mutex
	var said []line
	calling := make(chan struct{})
	go func() {
		sc := bufio.NewScanner(pipe)
		once := sync.Once{}
		for sc.Scan() {
			mu.Lock()
			said = append(said, line{time.Now(), sc.Text()})
			mu.Unlock()
			if sc.Text() == "calling" {
				once.Do(func() { close(calling) })
			}
		}
	}()
	select {
	case <-calling:
	case <-time.After(60 * time.Second):
		return out, errors.New("the mover never called")
	}

	// Watch the joints until they move.
	var moving time.Time
	deadline := time.Now().Add(60 * time.Second)
	for {
		q, err := a.JointPositions(ctx, nil)
		if err != nil {
			return out, err
		}
		if math.Abs(q[0]-j0[0]) > 1e-9 {
			moving = time.Now()
			break
		}
		if time.Now().After(deadline) {
			return out, errors.New("the arm never moved")
		}
		time.Sleep(5 * time.Millisecond)
	}
	time.Sleep(time.Until(moving.Add(actAfter)))

	acted := time.Now()
	switch sc.Action {
	case "kill":
		err = child.Process.Signal(syscall.SIGKILL)
	case "freeze":
		err = child.Process.Signal(syscall.SIGSTOP)
		frozen = true
	case "close":
		err = child.Process.Signal(syscall.SIGUSR1)
	case "stopall":
		err = rc.StopAll(ctx, nil)
	case "armstop":
		err = a.Stop(ctx, nil)
	case "stopplan":
		err = ms.StopPlan(ctx, motion.StopPlanReq{ComponentName: sc.Arm})
	case "none":
	}
	out.ActionTookMS = millis(time.Since(acted))
	out.ActionError = errText(err)
	out.MovingFromMS = -millis(acted.Sub(moving))

	// Watch until it has been still for a while, and long enough for viam-server to
	// end a silent session (2 s), or until the move must be over.
	last, lastChange := []float64(nil), time.Now()
	for {
		q, err := a.JointPositions(ctx, nil)
		if err != nil {
			return out, err
		}
		if last == nil || maxDiff(q, last) > 1e-9 {
			last, lastChange = q, time.Now()
		}
		now := time.Now()
		if (now.Sub(lastChange) > 1500*time.Millisecond && now.Sub(acted) > 4*time.Second) || now.Sub(acted) > 15*time.Second {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	out.ObservedForMS = millis(time.Since(acted))
	out.LastMovedMS = millis(lastChange.Sub(acted))
	end, _ := model.Transform(last)
	out.EndFromGoalMM = spatialmath.Compose(base, end).Point().Sub(goalPose.Point()).Norm()
	out.ReachedGoal = out.EndFromGoalMM < 1
	out.TurnedRad = last[0] - j0[0]

	resp, err := a.DoCommand(ctx, map[string]any{"events": true})
	if err == nil {
		for _, e := range resp["events"].([]any) {
			m := e.(map[string]any)
			at := time.Unix(0, int64(m["at"].(float64)))
			out.ArmEvents = append(out.ArmEvents, timed{millis(at.Sub(acted)), m["what"].(string)})
		}
	}
	mu.Lock()
	for _, l := range said {
		out.MoverSaid = append(out.MoverSaid, timed{millis(l.at.Sub(acted)), l.text})
	}
	mu.Unlock()
	return out, nil
}

func maxDiff(a, b []float64) float64 {
	d := 0.0
	for i := range a {
		d = math.Max(d, math.Abs(a[i]-b[i]))
	}
	return d
}

// runMover is the other process in a stop trial: it connects, starts the move, and
// says when its call returns. SIGUSR1 makes it close its connection.
func runMover(ctx context.Context, addr, how, armName, planFile string, _ time.Duration) error {
	b, err := os.ReadFile(planFile)
	if err != nil {
		return err
	}
	var mp moverPlan
	if err := json.Unmarshal(b, &mp); err != nil {
		return err
	}
	rc, err := connect(ctx, addr)
	if err != nil {
		return err
	}
	sig := make(chan os.Signal, 1)
	signal.Notify(sig, syscall.SIGUSR1)
	go func() {
		<-sig
		fmt.Println("closing")
		err := rc.Close(context.Background())
		fmt.Println("closed " + errText(err))
	}()
	ms, err := motion.FromProvider(rc, motionName)
	if err != nil {
		return err
	}
	a, err := arm.FromProvider(rc, armName)
	if err != nil {
		return err
	}
	if how == "move-touched" {
		// Moving the arm itself, even nowhere, ties it to this session.
		if err := a.MoveToJointPositions(ctx, j0, nil); err != nil {
			return err
		}
		fmt.Println("touched")
	}
	fmt.Println("calling")
	switch how {
	case "move", "move-touched":
		_, err = ms.Move(ctx, motion.MoveReq{
			ComponentName: armName,
			Destination:   referenceframe.NewPoseInFrame(referenceframe.World, mp.Goal.spatial()),
		})
	case "execute":
		_, err = ms.DoCommand(ctx, map[string]any{"execute": mp.Raw, "executeCheckStart": 0.01})
	case "direct":
		err = a.MoveThroughJointPositions(ctx, mp.Steps, nil, nil)
	default:
		err = fmt.Errorf("no such way to move: %s", how)
	}
	fmt.Println("returned " + errText(err))
	return nil
}
