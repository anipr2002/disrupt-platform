package simhumanoid

import (
	"context"
	"errors"
	"fmt"
	"math"
	"time"

	commonpb "go.viam.com/api/common/v1"

	"go.viam.com/rdk/components/arm"
	"go.viam.com/rdk/grpc"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/spatialmath"
)

// BodyModel is disrupt:sim:humanoid-body.
var BodyModel = resource.NewModel("disrupt", "sim", "humanoid-body")

// ErrReadOnly is what every move of the body answers.
var ErrReadOnly = errors.New("the body is read-only; move the arms with their own components")

func init() {
	resource.RegisterComponent(arm.API, BodyModel, resource.Registration[arm.Arm, *BodyConfig]{
		Constructor: NewBody,
	})
}

// BodyConfig describes the body.
type BodyConfig struct {
	// Joints is where its 15 joints stand, in degrees, in the model's order; zero
	// (straight legs, upright waist) if not given.
	Joints []float64 `json:"joints,omitempty"`
}

// Validate checks the configuration.
func (c *BodyConfig) Validate(path string) ([]string, []string, error) {
	if c.Joints != nil && len(c.Joints) != 15 {
		return nil, nil, fmt.Errorf("joints must have 15 entries, got %d", len(c.Joints))
	}
	return nil, nil, nil
}

// Body is the pelvis, legs and waist: an arm that serves its kinematics and refuses to
// move, as the G1 driver's body does.
type Body struct {
	resource.Named
	resource.AlwaysRebuild

	model  referenceframe.Model
	joints []float64 // radians
}

// NewBody builds the body.
func NewBody(
	ctx context.Context,
	deps resource.Dependencies,
	conf resource.Config,
	logger logging.Logger,
) (arm.Arm, error) {
	c, err := resource.NativeConfig[*BodyConfig](conf)
	if err != nil {
		return nil, err
	}
	model, err := BodyKinematics(conf.Name)
	if err != nil {
		return nil, err
	}
	joints := make([]float64, len(model.DoF()))
	for j, deg := range c.Joints {
		joints[j] = deg * math.Pi / 180
	}
	return &Body{Named: conf.ResourceName().AsNamed(), model: model, joints: joints}, nil
}

// JointPositions is where the joints stand, in radians.
func (b *Body) JointPositions(ctx context.Context, extra map[string]interface{}) ([]referenceframe.Input, error) {
	return append([]float64(nil), b.joints...), nil
}

// CurrentInputs is where the joints stand.
func (b *Body) CurrentInputs(ctx context.Context) ([]referenceframe.Input, error) {
	return b.JointPositions(ctx, nil)
}

// EndPosition is where torso_link is.
func (b *Body) EndPosition(ctx context.Context, extra map[string]interface{}) (spatialmath.Pose, error) {
	return b.model.Transform(b.joints)
}

// MoveToPosition is refused.
func (b *Body) MoveToPosition(ctx context.Context, pose spatialmath.Pose, extra map[string]interface{}) error {
	return ErrReadOnly
}

// MoveToJointPositions is refused.
func (b *Body) MoveToJointPositions(ctx context.Context, joints []referenceframe.Input, extra map[string]interface{}) error {
	return ErrReadOnly
}

// MoveThroughJointPositions is refused.
func (b *Body) MoveThroughJointPositions(
	ctx context.Context,
	positions [][]referenceframe.Input,
	options *arm.MoveOptions,
	extra map[string]interface{},
) error {
	return ErrReadOnly
}

// MoveThroughJointPositionsStreamed is refused.
func (b *Body) MoveThroughJointPositionsStreamed(
	ctx context.Context,
	batches <-chan []arm.TrajectoryPoint,
	responses chan<- arm.Response,
	extra map[string]interface{},
) error {
	return ErrReadOnly
}

// GoToInputs is refused.
func (b *Body) GoToInputs(ctx context.Context, steps ...[]referenceframe.Input) error {
	return ErrReadOnly
}

// Stop has nothing to stop.
func (b *Body) Stop(ctx context.Context, extra map[string]interface{}) error {
	return nil
}

// IsMoving is never.
func (b *Body) IsMoving(ctx context.Context) (bool, error) {
	return false, nil
}

// Kinematics is the body's tree.
func (b *Body) Kinematics(ctx context.Context) (referenceframe.Model, error) {
	return b.model, nil
}

// Geometries are the body's shapes where it stands.
func (b *Body) Geometries(ctx context.Context, extra map[string]interface{}) ([]spatialmath.Geometry, error) {
	shapes, err := b.model.Geometries(b.joints)
	if err != nil {
		return nil, err
	}
	return shapes.Geometries(), nil
}

// Get3DModels has none.
func (b *Body) Get3DModels(ctx context.Context, extra map[string]interface{}) (map[string]*commonpb.Mesh, error) {
	return map[string]*commonpb.Mesh{}, nil
}

// Properties says it takes no commands at all.
func (b *Body) Properties(ctx context.Context, extra map[string]interface{}) (arm.Properties, error) {
	return arm.Properties{}, nil
}

// SetManualMode is not simulated.
func (b *Body) SetManualMode(ctx context.Context, manual bool, enabledFor time.Duration, extra map[string]interface{}) error {
	return grpc.UnimplementedError
}

// ManualMode is not simulated.
func (b *Body) ManualMode(ctx context.Context, extra map[string]interface{}) (bool, error) {
	return false, grpc.UnimplementedError
}

// DoCommand has no commands, as the driver's body has none.
func (b *Body) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	return map[string]interface{}{"error": "the body has no commands; use an arm component"}, nil
}

// Close does nothing.
func (b *Body) Close(ctx context.Context) error {
	return nil
}
