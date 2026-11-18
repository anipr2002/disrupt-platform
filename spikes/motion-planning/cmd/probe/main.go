// Command probe runs the motion-planning spike's experiments against a stock
// viam-server. See ../../README.md for what each one asks and how to run it.
//
//	probe plan        -addr localhost:18098   how long plans take, and what they hold
//	probe preview     -addr localhost:18099   plan, then execute exactly what was planned
//	probe obstacles   -addr localhost:18098   a box in the way, and a goal inside one
//	probe constraints -addr localhost:18098   linear, orientation and pseudolinear constraints
//	probe stop        -addr localhost:18099   what stops a move, and what does not
//	probe cases       -addr localhost:18098 cases/*.json   boxes read from files
//	probe teleop      -addr localhost:18099   whether StopAll ends the teleop pipeline
//
// Each writes one JSON document to stdout. Progress goes to stderr.
package main

import (
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"time"

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/robot/client"
	"go.viam.com/utils/rpc"
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: probe plan|preview|obstacles|cases|constraints|stop|teleop|mover [flags]")
		os.Exit(2)
	}
	cmd, args := os.Args[1], os.Args[2:]
	fs := flag.NewFlagSet(cmd, flag.ExitOnError)
	addr := fs.String("addr", "localhost:18098", "the viam-server to use")
	runs := fs.Int("runs", 10, "how many times to repeat each timing")
	only := fs.String("only", "", "stop: run only scenarios whose name contains this")
	how := fs.String("how", "move", "mover: move, move-touched, execute or direct")
	armName := fs.String("arm", "", "mover: the arm to move")
	planFile := fs.String("plan", "", "mover: a JSON file holding the goal and the planned trajectory")
	closeAfter := fs.Duration("close-after", 0, "mover: close the connection this long after calling")
	if err := fs.Parse(args); err != nil {
		os.Exit(2)
	}

	ctx := context.Background()
	var out any
	var err error
	switch cmd {
	case "plan":
		out, err = runPlan(ctx, *addr, *runs)
	case "preview":
		out, err = runPreview(ctx, *addr)
	case "obstacles":
		out, err = runObstacles(ctx, *addr, *runs)
	case "teleop":
		out, err = runTeleop(ctx, *addr)
	case "cases":
		out, err = runCases(ctx, *addr, fs.Args())
	case "constraints":
		out, err = runConstraints(ctx, *addr, *runs)
	case "stop":
		out, err = runStop(ctx, *addr, *only, *runs)
	case "mover":
		err = runMover(ctx, *addr, *how, *armName, *planFile, *closeAfter)
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	default:
		err = fmt.Errorf("no such experiment: %s", cmd)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "failed:", err)
		os.Exit(1)
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetIndent("", "  ")
	if err := enc.Encode(out); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

// connect reaches the machine straight over gRPC, as the app's Connect page shows,
// keeping a session alive as the SDK does by default.
func connect(ctx context.Context, addr string) (*client.RobotClient, error) {
	return dial(ctx, addr)
}

// connectNoSession is for the planning experiments, which move nothing that needs a
// session's safety net. On this computer under heavy load the SDK's heartbeats can
// be starved for over two seconds, and a session viam-server has ended fails every
// later call with SESSION_EXPIRED.
func connectNoSession(ctx context.Context, addr string) (*client.RobotClient, error) {
	return dial(ctx, addr, client.WithDisableSessions())
}

func dial(ctx context.Context, addr string, opts ...client.RobotClientOption) (*client.RobotClient, error) {
	logger := logging.NewLogger("probe")
	logger.SetLevel(logging.ERROR)
	return client.New(ctx, addr, logger, append(opts,
		client.WithDialOptions(
			rpc.WithWebRTCOptions(rpc.DialWebRTCOptions{Disable: true}),
			rpc.WithAllowInsecureDowngrade(),
		),
	)...)
}

// load is this computer's load average, to state beside every timing.
func load() string {
	b, err := exec.Command("sysctl", "-n", "vm.loadavg").Output()
	if err != nil {
		return "unknown"
	}
	return strings.Trim(strings.TrimSpace(string(b)), "{} ")
}

func logf(format string, a ...any) {
	fmt.Fprintf(os.Stderr, time.Now().Format("15:04:05.000 ")+format+"\n", a...)
}

func millis(d time.Duration) float64 { return float64(d.Microseconds()) / 1000 }
