package main

import (
	"context"
	"fmt"
	"math"
	"math/rand"

	"github.com/golang/geo/r3"
	commonpb "go.viam.com/api/common/v1"
	armpb "go.viam.com/api/component/arm/v1"
	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/referenceframe"
	"go.viam.com/rdk/spatialmath"
	"go.viam.com/utils/rpc"
	"gonum.org/v1/gonum/num/quat"
	"google.golang.org/protobuf/encoding/protojson"
)

// kinematicsCheck asks for an arm's kinematics the way any client can, places the arm
// with a few lines of its own (not the RDK's forward kinematics), and compares the
// result with the RDK's. If they agree, a renderer given the same message can draw
// the arm at any joint positions, which is what drawing a planned path needs.
type kinematicsCheck struct {
	Format        string   `json:"format"`
	ModelBytes    int      `json:"model_json_bytes"`
	Links         int      `json:"links"`
	Joints        []string `json:"joints"`
	JointTypes    []string `json:"joint_types"`
	OutputFrames  []string `json:"output_frames"`
	Collisions    int      `json:"collision_geometries"`
	Visuals       int      `json:"visual_geometries"`
	Trials        int      `json:"trials"`
	MaxEndMM      float64  `json:"max_end_position_error_mm"`
	MaxEndDeg     float64  `json:"max_end_orientation_error_deg"`
	MaxGeometryMM float64  `json:"max_geometry_centre_error_mm"`
	// The error had geometry been hung from the link itself, as one might guess.
	ChildAnchorMM float64  `json:"error_if_hung_from_the_link_mm"`
	Matched       int      `json:"geometries_matched_per_trial"`
	RDKLabels     []string `json:"rdk_geometry_labels"`
}

func checkKinematics(ctx context.Context, addr, armName string, rdkModel referenceframe.Model) (*kinematicsCheck, *commonpb.KinematicModel, error) {
	logger := logging.NewLogger("kin")
	logger.SetLevel(logging.ERROR)
	conn, err := rpc.Dial(ctx, addr, logger,
		rpc.WithInsecure(), rpc.WithWebRTCOptions(rpc.DialWebRTCOptions{Disable: true}))
	if err != nil {
		return nil, nil, err
	}
	defer conn.Close()
	resp, err := armpb.NewArmServiceClient(conn).GetKinematics(ctx, &commonpb.GetKinematicsRequest{Name: armName})
	if err != nil {
		return nil, nil, err
	}
	m := resp.GetModel()
	if m == nil {
		return nil, nil, fmt.Errorf("no model in the response (format %v, %d bytes of file)", resp.GetFormat(), len(resp.GetKinematicsData()))
	}
	b, _ := protojson.Marshal(m)
	out := &kinematicsCheck{
		Format: resp.GetFormat().String(), ModelBytes: len(b), Links: len(m.Links), OutputFrames: m.OutputFrames,
	}
	for _, j := range m.Joints {
		out.Joints = append(out.Joints, j.Id)
		out.JointTypes = append(out.JointTypes, j.Type.String())
	}
	for _, l := range m.Links {
		out.Collisions += len(l.Collision)
		out.Visuals += len(l.Visual)
	}

	rng := rand.New(rand.NewSource(1))
	out.Trials = 50
	for t := 0; t < out.Trials; t++ {
		q := make([]float64, len(m.Joints))
		for i := range q {
			q[i] = (rng.Float64()*2 - 1) * math.Pi
		}
		frames, end, err := placeArm(m, q)
		if err != nil {
			return nil, nil, err
		}
		want, err := rdkModel.Transform(q)
		if err != nil {
			return nil, nil, err
		}
		out.MaxEndMM = math.Max(out.MaxEndMM, end.Point().Sub(want.Point()).Norm())
		out.MaxEndDeg = math.Max(out.MaxEndDeg, degreesBetween(end.Orientation(), want.Orientation()))

		// Collision geometries, placed by our own walk, against the RDK's.
		gif, err := rdkModel.Geometries(q)
		if err != nil {
			return nil, nil, err
		}
		rdk := gif.Geometries()
		matched := 0
		for _, l := range m.Links {
			for _, g := range l.Collision {
				c := g.GetCenter()
				local := spatialmath.NewPose(r3.Vector{X: c.GetX(), Y: c.GetY(), Z: c.GetZ()},
					&spatialmath.OrientationVectorDegrees{OX: c.GetOX(), OY: c.GetOY(), OZ: c.GetOZ(), Theta: c.GetTheta()})
				// A link's geometry hangs from the link's parent, not from the link
				// itself: the RDK places it there (referenceframe/frame_system.go,
				// FrameSystemGeometriesForFrames), so a renderer must too.
				at, ok := frames[l.Parent]
				if !ok {
					at = spatialmath.NewZeroPose()
				}
				placed := spatialmath.Compose(at, local).Point()
				if t == 0 {
					wrong := spatialmath.Compose(frames[l.Id], local).Point()
					out.ChildAnchorMM = math.Max(out.ChildAnchorMM, closest(rdk, wrong))
				}
				out.MaxGeometryMM = math.Max(out.MaxGeometryMM, closest(rdk, placed))
				matched++
			}
		}
		out.Matched = matched
		if t == 0 {
			for _, r := range rdk {
				out.RDKLabels = append(out.RDKLabels, r.Label())
			}
		}
	}
	return out, m, nil
}

// placeArm walks the model's tree from its root and returns where every link and
// joint is, and where its output frame is, with the joints at q (radians, or mm for
// a prismatic joint), in the order the model lists its joints.
func placeArm(m *commonpb.KinematicModel, q []float64) (map[string]spatialmath.Pose, spatialmath.Pose, error) {
	parent := map[string]string{}
	local := map[string]func() spatialmath.Pose{}
	for _, l := range m.Links {
		l := l
		parent[l.Id] = l.Parent
		local[l.Id] = func() spatialmath.Pose { return linkPose(l.GetPose()) }
	}
	for i, j := range m.Joints {
		i, j := i, j
		parent[j.Id] = j.Parent
		axis := r3.Vector{X: j.GetAxis().GetX(), Y: j.GetAxis().GetY(), Z: j.GetAxis().GetZ()}
		local[j.Id] = func() spatialmath.Pose {
			if i >= len(q) {
				return spatialmath.NewZeroPose()
			}
			if j.Type == commonpb.JointType_JOINT_TYPE_PRISMATIC {
				return spatialmath.NewPoseFromPoint(axis.Normalize().Mul(q[i]))
			}
			return spatialmath.NewPoseFromOrientation(&spatialmath.R4AA{Theta: q[i], RX: axis.X, RY: axis.Y, RZ: axis.Z})
		}
	}
	placed := map[string]spatialmath.Pose{}
	var place func(id string, depth int) (spatialmath.Pose, error)
	place = func(id string, depth int) (spatialmath.Pose, error) {
		if p, ok := placed[id]; ok {
			return p, nil
		}
		if depth > 1000 {
			return nil, fmt.Errorf("loop at %s", id)
		}
		f, ok := local[id]
		if !ok {
			// The root's parent is the arm's own base, or world.
			return spatialmath.NewZeroPose(), nil
		}
		up, err := place(parent[id], depth+1)
		if err != nil {
			return nil, err
		}
		p := spatialmath.Compose(up, f())
		placed[id] = p
		return p, nil
	}
	for id := range local {
		if _, err := place(id, 0); err != nil {
			return nil, nil, err
		}
	}
	end := ""
	if len(m.OutputFrames) > 0 {
		end = m.OutputFrames[len(m.OutputFrames)-1]
	} else {
		// The one link nothing hangs from.
		hasChild := map[string]bool{}
		for _, p := range parent {
			hasChild[p] = true
		}
		for _, l := range m.Links {
			if !hasChild[l.Id] {
				end = l.Id
			}
		}
	}
	p, ok := placed[end]
	if !ok {
		return nil, nil, fmt.Errorf("no output frame %q", end)
	}
	return placed, p, nil
}

func linkPose(lp *commonpb.LinkPose) spatialmath.Pose {
	t := lp.GetTranslation()
	pt := r3.Vector{X: t.GetX(), Y: t.GetY(), Z: t.GetZ()}
	var o spatialmath.Orientation = spatialmath.NewZeroOrientation()
	switch {
	case lp.GetQuaternion() != nil:
		qq := lp.GetQuaternion()
		o = (*spatialmath.Quaternion)(&quat.Number{Real: qq.W, Imag: qq.X, Jmag: qq.Y, Kmag: qq.Z})
	case lp.GetOrientationVector() != nil:
		ov := lp.GetOrientationVector()
		o = &spatialmath.OrientationVectorDegrees{OX: ov.OX, OY: ov.OY, OZ: ov.OZ, Theta: ov.Theta}
	case lp.GetEulerAngles() != nil:
		e := lp.GetEulerAngles()
		d := math.Pi / 180
		o = &spatialmath.EulerAngles{Roll: e.Roll * d, Pitch: e.Pitch * d, Yaw: e.Yaw * d}
	case lp.GetAxisAngles() != nil:
		a := lp.GetAxisAngles()
		o = &spatialmath.R4AA{Theta: a.Theta * math.Pi / 180, RX: a.Rx, RY: a.Ry, RZ: a.Rz}
	}
	return spatialmath.NewPose(pt, o)
}

func closest(gs []spatialmath.Geometry, p r3.Vector) float64 {
	best := math.Inf(1)
	for _, g := range gs {
		best = math.Min(best, g.Pose().Point().Sub(p).Norm())
	}
	return best
}
