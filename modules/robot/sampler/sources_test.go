package sampler

import (
	"reflect"
	"testing"

	"google.golang.org/protobuf/types/known/structpb"
)

func value(t *testing.T, v interface{}) *structpb.Value {
	t.Helper()
	out, err := structpb.NewValue(v)
	if err != nil {
		t.Fatal(err)
	}
	return out
}

func TestFlattenShouldNameNestedNumbersByTheirPathInOrder(t *testing.T) {
	readings := map[string]*structpb.Value{
		"velocity": value(t, map[string]interface{}{"y": 2.0, "x": 1.0}),
		"cells":    value(t, []interface{}{3.0, 4.0}),
		"amps":     value(t, 0.5),
	}

	got := Flatten(readings)

	want := []Reading{
		{Name: "amps", Value: 0.5},
		{Name: "cells/0", Value: 3},
		{Name: "cells/1", Value: 4},
		{Name: "velocity/x", Value: 1},
		{Name: "velocity/y", Value: 2},
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v", got)
	}
}

func TestFlattenShouldTurnTrueAndFalseIntoOneAndZeroAndLeaveOutText(t *testing.T) {
	readings := map[string]*structpb.Value{
		"on":    value(t, true),
		"off":   value(t, false),
		"label": value(t, "left"),
		"none":  value(t, nil),
	}

	got := Flatten(readings)

	want := []Reading{{Name: "off", Value: 0}, {Name: "on", Value: 1}}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v", got)
	}
}
