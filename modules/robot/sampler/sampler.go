// Package sampler reads components on the machine itself, many times a second, and
// times each reading there. Model disrupt:robot:sampler, a generic service.
//
// The app reading a component across the network can only guess when a reading was
// taken: it takes the time halfway between asking and hearing back, on its own clock,
// and a late answer moves the reading. This service reads the components it is given
// on the machine, times each reading halfway through its own call on the machine's
// clock, and keeps the samples until the app fetches them, many at once:
//
//	{"disrupt": "hello"}                       what it samples, and how often
//	{"disrupt": "samples", "after": n}         every sample after the one numbered n
//
// A sample's signal has the name and unit the app gives it when it reads the
// component itself (`motor1/position`, in rev), so nothing downstream changes but the
// times. Samples are numbered with no gaps; the app is told how many it missed if it
// fell behind by more than the buffer holds.
package sampler

import (
	"context"
	"errors"
	"fmt"
	"sync"
	"time"

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/generic"
)

// Model is disrupt:robot:sampler.
var Model = resource.NewModel("disrupt", "robot", "sampler")

// Version is what this service can do, for the app to tell older ones apart.
const Version = 1

const (
	// DefaultRateHz is how often the components are read unless told otherwise.
	DefaultRateHz = 200
	// MostRateHz is the fastest it reads: past this, reads through viam-server take
	// longer than the time between them.
	MostRateHz = 2000
	// Kept is how many seconds of samples wait for the app.
	Kept = 10 * time.Second
	// MostSignals is how many signals the buffer is sized for, at most.
	MostSignals = 64
	// MostGiven is the most samples one `samples` request gives back.
	MostGiven = 50_000
)

func init() {
	resource.RegisterService(generic.API, Model, resource.Registration[resource.Resource, *Config]{
		Constructor: New,
	})
}

// Config names the components to read and how often.
type Config struct {
	Components []string `json:"components"`
	RateHz     float64  `json:"rate_hz,omitempty"`
}

// rate is how often to read, per second.
func (c *Config) rate() float64 {
	if c.RateHz == 0 {
		return DefaultRateHz
	}
	return c.RateHz
}

// Validate needs at least one component and a rate it can keep, and depends on the
// components.
func (c *Config) Validate(path string) ([]string, []string, error) {
	if len(c.Components) == 0 {
		return nil, nil, errors.New("components is needed: the names of the components to sample")
	}
	if rate := c.rate(); rate < 0 || rate > MostRateHz {
		return nil, nil, fmt.Errorf("rate_hz must be more than 0 and at most %d", MostRateHz)
	}
	return c.Components, nil, nil
}

// Sampler reads its components on its own goroutine until closed.
type Sampler struct {
	resource.Named
	resource.AlwaysRebuild

	core       *Core
	components []string
	rateHz     float64
	cancel     context.CancelFunc
	done       sync.WaitGroup
}

// New finds the components among its dependencies and starts reading them.
func New(
	ctx context.Context,
	deps resource.Dependencies,
	conf resource.Config,
	logger logging.Logger,
) (resource.Resource, error) {
	attributes, err := resource.NativeConfig[*Config](conf)
	if err != nil {
		return nil, err
	}
	sources := make([]Source, 0, len(attributes.Components))
	for _, wanted := range attributes.Components {
		source, err := find(deps, wanted)
		if err != nil {
			return nil, err
		}
		sources = append(sources, source)
	}
	rate := attributes.rate()
	capacity := int(rate*Kept.Seconds()) * MostSignals
	core := NewCore(sources, capacity, func() int64 { return time.Now().UnixNano() })
	// Its own context: viam-server cancels the one a constructor is given once it
	// returns.
	running, cancel := context.WithCancel(context.Background())
	s := &Sampler{
		Named:      conf.ResourceName().AsNamed(),
		core:       core,
		components: attributes.Components,
		rateHz:     rate,
		cancel:     cancel,
	}
	s.done.Add(1)
	go s.run(running, time.Duration(float64(time.Second)/rate))
	logger.Infow("sampling", "components", attributes.Components, "rate_hz", rate)
	return s, nil
}

func find(deps resource.Dependencies, wanted string) (Source, error) {
	for name, res := range deps {
		if name.ShortName() == wanted {
			return SourceFor(name, res)
		}
	}
	return nil, fmt.Errorf("cannot sample %s: the machine has no component by that name", wanted)
}

func (s *Sampler) run(ctx context.Context, every time.Duration) {
	defer s.done.Done()
	tick := time.NewTicker(every)
	defer tick.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
			s.core.Tick(ctx)
		}
	}
}

// Close stops reading and waits for the last read to finish.
func (s *Sampler) Close(ctx context.Context) error {
	s.cancel()
	s.done.Wait()
	return nil
}

// DoCommand answers the requests in the package's description.
func (s *Sampler) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	switch cmd["disrupt"] {
	case "hello":
		components := make([]interface{}, len(s.components))
		for i, c := range s.components {
			components[i] = c
		}
		return map[string]interface{}{
			"sampler":    Version,
			"components": components,
			"rate_hz":    s.rateHz,
		}, nil
	case "samples":
		after, _ := cmd["after"].(float64)
		if after < 0 {
			after = 0
		}
		return s.core.Batch(uint64(after), MostGiven), nil
	default:
		return nil, fmt.Errorf("unknown request %v: ask for hello or samples", cmd["disrupt"])
	}
}
