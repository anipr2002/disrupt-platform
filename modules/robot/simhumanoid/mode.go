package simhumanoid

import (
	"context"
	"fmt"
	"sync"

	"go.viam.com/rdk/components/generic"
	toggleswitch "go.viam.com/rdk/components/switch"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
)

// ModeModel is disrupt:sim:humanoid-mode.
var ModeModel = resource.NewModel("disrupt", "sim", "humanoid-mode")

// GenericModel is disrupt:sim:humanoid, the generic component.
var GenericModel = resource.NewModel("disrupt", "sim", "humanoid")

// Modes are the switch's positions, in the G1 driver's order. On a real robot the first
// two take the torque from every motor.
var Modes = []string{"zero_torque", "damp", "sit", "stand", "walk"}

// stand is where the switch starts: the robot standing.
const stand = 3

func init() {
	resource.RegisterComponent(toggleswitch.API, ModeModel, resource.Registration[toggleswitch.Switch, resource.NoNativeConfig]{
		Constructor: func(ctx context.Context, deps resource.Dependencies, conf resource.Config, logger logging.Logger) (toggleswitch.Switch, error) {
			return NewMode(conf.ResourceName().AsNamed()), nil
		},
	})
	resource.RegisterComponent(generic.API, GenericModel, resource.Registration[resource.Resource, resource.NoNativeConfig]{
		Constructor: func(ctx context.Context, deps resource.Dependencies, conf resource.Config, logger logging.Logger) (resource.Resource, error) {
			return NewGeneric(conf.ResourceName().AsNamed()), nil
		},
	})
}

// Mode is the robot's mode, as a switch.
type Mode struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable

	mu       sync.Mutex
	position uint32
}

// NewMode builds the switch, standing.
func NewMode(named resource.Named) *Mode {
	return &Mode{Named: named, position: stand}
}

// SetPosition changes the mode.
func (m *Mode) SetPosition(ctx context.Context, position uint32, extra map[string]interface{}) error {
	if int(position) >= len(Modes) {
		return fmt.Errorf("position %d out of range [0,%d)", position, len(Modes))
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	m.position = position
	return nil
}

// GetPosition is the mode now.
func (m *Mode) GetPosition(ctx context.Context, extra map[string]interface{}) (uint32, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.position, nil
}

// GetNumberOfPositions names the modes.
func (m *Mode) GetNumberOfPositions(ctx context.Context, extra map[string]interface{}) (uint32, []string, error) {
	return uint32(len(Modes)), append([]string(nil), Modes...), nil
}

// DoCommand answers {"mode": true} with the mode's label, for a test to read without
// the switch's own API.
func (m *Mode) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	if _, ok := cmd["mode"]; !ok {
		return map[string]interface{}{}, nil
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	return map[string]interface{}{"mode": Modes[m.position]}, nil
}

// Generic takes the G1 driver's DoCommands that change the robot's mode, and remembers
// each it took, which it gives back for {"taken": true}.
type Generic struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable

	mu    sync.Mutex
	taken []interface{}
}

// NewGeneric builds the component.
func NewGeneric(named resource.Named) *Generic {
	return &Generic{Named: named}
}

// DoCommand takes {"command": "set_fsm_id", "id": n}, {"command": "try_fsm"},
// {"command": "ready_to_move", "force": bool} and the read-only {"command":
// "get_modes"}, answering {"rc": 0}; {"taken": true} lists the commands taken so far.
func (g *Generic) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	g.mu.Lock()
	defer g.mu.Unlock()
	if _, ok := cmd["taken"]; ok {
		return map[string]interface{}{"taken": append([]interface{}(nil), g.taken...)}, nil
	}
	switch name, _ := cmd["command"].(string); name {
	case "set_fsm_id", "try_fsm", "ready_to_move":
		g.taken = append(g.taken, cmd)
		return map[string]interface{}{"rc": 0.0}, nil
	case "get_modes":
		return map[string]interface{}{"rc": 0.0, "fsm_id": 200.0}, nil
	default:
		return map[string]interface{}{"error": fmt.Sprintf("unknown command: %v", cmd["command"])}, nil
	}
}
