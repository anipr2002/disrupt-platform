package simrover

import (
	"context"
	"errors"
	"math"
	"testing"

	"go.viam.com/rdk/components/movementsensor"
	"go.viam.com/rdk/spatialmath"
)

func at(p Pose, t Twist) func(context.Context) (Pose, Twist, error) {
	return func(context.Context) (Pose, Twist, error) { return p, t, nil }
}

// metresPerDegree is how far one degree of latitude is on golang-geo's Earth.
const metresPerDegree = earthRadiusKm * 1000 * math.Pi / 180

func TestOdometryShouldGiveMetresAsViamServersWheeledOdometryDoes(t *testing.T) {
	o := NewOdometry(movementsensor.Named("odometry"), nil, at(Pose{X: -1500, Y: 2500}, Twist{}))

	got, err := o.Readings(context.Background(), nil)

	if err != nil || got["position_meters_X"] != -1.5 || got["position_meters_Y"] != 2.5 {
		t.Fatalf("got %v, %v", got, err)
	}
}

func TestOdometryShouldPutYNorthAndXEastOfZeroZero(t *testing.T) {
	o := NewOdometry(movementsensor.Named("odometry"), nil, at(Pose{X: 300, Y: 400}, Twist{}))

	point, _, _ := o.Position(context.Background(), nil)

	if !near(point.Lat()*metresPerDegree, 0.4, 1e-6) || !near(point.Lng()*metresPerDegree, 0.3, 1e-6) {
		t.Fatalf("got %v, %v", point.Lat()*metresPerDegree, point.Lng()*metresPerDegree)
	}
}

func TestOdometryShouldTurnAboutZInRadians(t *testing.T) {
	o := NewOdometry(movementsensor.Named("odometry"), nil, at(Pose{Theta: 1.25}, Twist{}))

	got, _ := o.Orientation(context.Background(), nil)

	ov, ok := got.(*spatialmath.OrientationVector)
	if !ok || ov.Theta != 1.25 || ov.OZ != 1 {
		t.Fatalf("got %#v", got)
	}
}

func TestOdometryShouldHaveNoCompass(t *testing.T) {
	o := NewOdometry(movementsensor.Named("odometry"), nil, at(Pose{}, Twist{}))

	_, err := o.CompassHeading(context.Background(), nil)

	if !errors.Is(err, movementsensor.ErrMethodUnimplementedCompassHeading) {
		t.Fatalf("got %v", err)
	}
}

func TestGPSShouldGivePlacesFromWhereItStarted(t *testing.T) {
	gps := &GPS{Lat: 40, Lng: -74}
	o := NewOdometry(movementsensor.Named("gps"), gps, at(Pose{Y: 10_000}, Twist{}))

	point, _, _ := o.Position(context.Background(), nil)

	if !near((point.Lat()-40)*metresPerDegree, 10, 1e-3) || !near(point.Lng(), -74, 1e-9) {
		t.Fatalf("got %v, %v", point.Lat(), point.Lng())
	}
}

func TestGPSShouldDriveEastWhenStartingFacingEast(t *testing.T) {
	gps := &GPS{Lat: 0, Lng: 0, HeadingDeg: 90}
	o := NewOdometry(movementsensor.Named("gps"), gps, at(Pose{Y: 1000}, Twist{}))

	point, _, _ := o.Position(context.Background(), nil)

	if !near(point.Lng()*metresPerDegree, 1, 1e-6) || !near(point.Lat(), 0, 1e-12) {
		t.Fatalf("got %v, %v", point.Lat(), point.Lng())
	}
}

func TestGPSShouldGiveACompassHeadingClockwiseFromNorth(t *testing.T) {
	gps := &GPS{HeadingDeg: 10}
	// Turned 30° anticlockwise, it faces 340°.
	o := NewOdometry(movementsensor.Named("gps"), gps, at(Pose{Theta: math.Pi / 6}, Twist{}))

	got, err := o.CompassHeading(context.Background(), nil)

	if err != nil || !near(got, 340, 1e-9) {
		t.Fatalf("got %v, %v", got, err)
	}
}

func TestGPSShouldHaveNoOrientationNorMetres(t *testing.T) {
	o := NewOdometry(movementsensor.Named("gps"), &GPS{}, at(Pose{}, Twist{}))

	readings, err := o.Readings(context.Background(), nil)

	_, metres := readings["position_meters_X"]
	_, orientation := readings["orientation"]
	if err != nil || metres || orientation {
		t.Fatalf("got %v, %v", readings, err)
	}
}

func TestOdometryShouldPassOnTheBasesSilence(t *testing.T) {
	quiet := errors.New("no answer")
	o := NewOdometry(movementsensor.Named("odometry"), nil, func(context.Context) (Pose, Twist, error) {
		return Pose{}, Twist{}, quiet
	})

	_, err := o.Readings(context.Background(), nil)

	if !errors.Is(err, quiet) {
		t.Fatalf("got %v", err)
	}
}
