package sampler

import (
	"context"
	"fmt"
	"sort"
	"strconv"

	"go.viam.com/rdk/components/encoder"
	"go.viam.com/rdk/components/motor"
	"go.viam.com/rdk/components/movementsensor"
	"go.viam.com/rdk/components/powersensor"
	"go.viam.com/rdk/components/sensor"
	"go.viam.com/rdk/components/servo"
	"go.viam.com/rdk/protoutils"
	"go.viam.com/rdk/resource"
	"google.golang.org/protobuf/types/known/structpb"
)

// SourceFor reads `res`, a component called `name`, the way the app does when it reads
// the same component itself, so each signal has the same name and unit either way.
func SourceFor(name resource.Name, res resource.Resource) (Source, error) {
	component := name.ShortName()
	switch name.API {
	case motor.API:
		if m, ok := res.(motor.Motor); ok {
			return motorSource{component, m}, nil
		}
	case encoder.API:
		if e, ok := res.(encoder.Encoder); ok {
			return encoderSource{component, e}, nil
		}
	case servo.API:
		if s, ok := res.(servo.Servo); ok {
			return servoSource{component, s}, nil
		}
	case sensor.API, movementsensor.API, powersensor.API:
		if s, ok := res.(resource.Sensor); ok {
			return readingsSource{component, s}, nil
		}
	default:
		return nil, fmt.Errorf("cannot sample %s: it is a %s, and only motors, encoders, servos and sensors are sampled", component, name.API)
	}
	return nil, fmt.Errorf("cannot sample %s: it does not behave as a %s", component, name.API)
}

type motorSource struct {
	name  string
	motor motor.Motor
}

func (s motorSource) Component() string { return s.name }

// Read gives where the motor is and how hard it is driven. A motor with no encoder
// cannot say where it is, but can still say how hard it is driven.
func (s motorSource) Read(ctx context.Context) ([]Reading, error) {
	_, power, err := s.motor.IsPowered(ctx, nil)
	if err != nil {
		return nil, err
	}
	readings := make([]Reading, 0, 2)
	if position, err := s.motor.Position(ctx, nil); err == nil {
		readings = append(readings, Reading{"position", "rev", position})
	}
	return append(readings, Reading{"power", "", power}), nil
}

type encoderSource struct {
	name    string
	encoder encoder.Encoder
}

func (s encoderSource) Component() string { return s.name }

func (s encoderSource) Read(ctx context.Context) ([]Reading, error) {
	position, kind, err := s.encoder.Position(ctx, encoder.PositionTypeUnspecified, nil)
	if err != nil {
		return nil, err
	}
	unit := ""
	switch kind {
	case encoder.PositionTypeTicks:
		unit = "ticks"
	case encoder.PositionTypeDegrees:
		unit = "°"
	}
	return []Reading{{"position", unit, position}}, nil
}

type servoSource struct {
	name  string
	servo servo.Servo
}

func (s servoSource) Component() string { return s.name }

func (s servoSource) Read(ctx context.Context) ([]Reading, error) {
	position, err := s.servo.Position(ctx, nil)
	if err != nil {
		return nil, err
	}
	return []Reading{{"position", "°", float64(position)}}, nil
}

type readingsSource struct {
	name   string
	sensor resource.Sensor
}

func (s readingsSource) Component() string { return s.name }

// Read gives every number in the readings, as they would arrive over the network:
// converted the way viam-server converts them, then flattened. The app gives units
// to the readings Viam documents units for.
func (s readingsSource) Read(ctx context.Context) ([]Reading, error) {
	raw, err := s.sensor.Readings(ctx, nil)
	if err != nil {
		return nil, err
	}
	converted, err := protoutils.ReadingGoToProto(raw)
	if err != nil {
		return nil, err
	}
	return Flatten(converted), nil
}

// Flatten gives every number in `readings` with the path that leads to it, in name
// order: nested objects and lists add a level to the name (`velocity/x`, `cells/0`),
// true and false become 1 and 0, and text and empty values are left out. The app
// flattens readings it reads itself by the same rule.
func Flatten(readings map[string]*structpb.Value) []Reading {
	var out []Reading
	for key, value := range readings {
		collect(key, value, &out)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	return out
}

func collect(path string, value *structpb.Value, into *[]Reading) {
	switch kind := value.GetKind().(type) {
	case *structpb.Value_NumberValue:
		*into = append(*into, Reading{Name: path, Value: kind.NumberValue})
	case *structpb.Value_BoolValue:
		number := 0.0
		if kind.BoolValue {
			number = 1
		}
		*into = append(*into, Reading{Name: path, Value: number})
	case *structpb.Value_StructValue:
		for key, inner := range kind.StructValue.GetFields() {
			collect(path+"/"+key, inner, into)
		}
	case *structpb.Value_ListValue:
		for i, inner := range kind.ListValue.GetValues() {
			collect(path+"/"+strconv.Itoa(i), inner, into)
		}
	}
}
