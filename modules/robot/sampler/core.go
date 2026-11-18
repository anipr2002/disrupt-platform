package sampler

import (
	"context"
	"math"
	"strconv"
	"sync"
)

// Reading is one number a component gave, named within it: `position`, `velocity/x`.
type Reading struct {
	Name  string
	Unit  string
	Value float64
}

// Source is a component this sampler reads.
type Source interface {
	// Component is the component's name, which starts the name of each signal.
	Component() string
	// Read reads every number the component offers, once.
	Read(ctx context.Context) ([]Reading, error)
}

// Signal is one series of samples: `motor1/position`.
type Signal struct {
	Name string
	Unit string
}

// Core reads its sources each time it is told to, times each reading where it was
// taken, and keeps the samples for the app to fetch. It holds no Viam types, so the
// rules can be tested.
type Core struct {
	sources []Source
	buffer  *Buffer
	now     func() int64

	mu       sync.Mutex
	signals  []Signal
	index    map[string]int
	byPart   map[string][]int
	problems map[string]string
}

// NewCore reads `sources` into a buffer of `capacity` samples, timed by `now`, which
// gives nanoseconds since 1970.
func NewCore(sources []Source, capacity int, now func() int64) *Core {
	return &Core{
		sources:  sources,
		buffer:   NewBuffer(capacity),
		now:      now,
		index:    map[string]int{},
		byPart:   map[string][]int{},
		problems: map[string]string{},
	}
}

// signal is the index of the signal called `name`, added to the table the first time.
func (c *Core) signal(component, name, unit string) int {
	c.mu.Lock()
	defer c.mu.Unlock()
	full := component + "/" + name
	if i, ok := c.index[full]; ok {
		return i
	}
	c.signals = append(c.signals, Signal{Name: full, Unit: unit})
	i := len(c.signals) - 1
	c.index[full] = i
	c.byPart[component] = append(c.byPart[component], i)
	return i
}

// Tick reads every source once. Each reading is timed halfway through its own call,
// on this machine's clock, so the time is off by at most half of how long the
// component took to answer, however far away the app is.
func (c *Core) Tick(ctx context.Context) {
	for _, source := range c.sources {
		start := c.now()
		readings, err := source.Read(ctx)
		end := c.now()
		at := start + (end-start)/2
		component := source.Component()
		if err != nil {
			c.mu.Lock()
			c.problems[component] = err.Error()
			known := append([]int(nil), c.byPart[component]...)
			c.mu.Unlock()
			// A gap in each of its signals, as the app puts one when a component
			// stops answering.
			for _, i := range known {
				c.buffer.Add(at, i, math.NaN())
			}
			continue
		}
		c.mu.Lock()
		delete(c.problems, component)
		c.mu.Unlock()
		for _, reading := range readings {
			c.buffer.Add(at, c.signal(component, reading.Name, reading.Unit), reading.Value)
		}
	}
}

// Batch is what the app is given in answer to `samples`: every sample after the one
// numbered `after`, at most `most`, grouped by signal, as DoCommand can carry it.
// Every number DoCommand carries is a 64-bit float, which cannot hold a time in
// nanoseconds since 1970 exactly, so times are given as text, and each sample as its
// distance from the first in the batch.
func (c *Core) Batch(after uint64, most int) map[string]interface{} {
	samples, dropped := c.buffer.Since(after, most)
	next := after
	if len(samples) > 0 {
		next = samples[len(samples)-1].Seq
	} else if newest := c.buffer.Newest(); after > newest {
		// The sampler started again and numbers from 1: start over with it.
		next = newest
	}
	c.mu.Lock()
	signals := append([]Signal(nil), c.signals...)
	problems := map[string]interface{}{}
	for component, problem := range c.problems {
		problems[component] = problem
	}
	c.mu.Unlock()

	batch := map[string]interface{}{
		"now_ns":   strconv.FormatInt(c.now(), 10),
		"next":     float64(next),
		"dropped":  float64(dropped),
		"problems": problems,
		"signals":  []interface{}{},
	}
	if len(samples) == 0 {
		return batch
	}
	t0 := samples[0].TNs
	type series struct {
		dt     []interface{}
		values []interface{}
	}
	bySignal := map[int]*series{}
	order := []int{}
	for _, s := range samples {
		one, ok := bySignal[s.Signal]
		if !ok {
			one = &series{}
			bySignal[s.Signal] = one
			order = append(order, s.Signal)
		}
		one.dt = append(one.dt, float64(s.TNs-t0))
		if math.IsNaN(s.Value) {
			one.values = append(one.values, nil)
		} else {
			one.values = append(one.values, s.Value)
		}
	}
	out := make([]interface{}, 0, len(order))
	for _, i := range order {
		out = append(out, map[string]interface{}{
			"name":   signals[i].Name,
			"unit":   signals[i].Unit,
			"dt_ns":  bySignal[i].dt,
			"values": bySignal[i].values,
		})
	}
	batch["t0_ns"] = strconv.FormatInt(t0, 10)
	batch["signals"] = out
	return batch
}
