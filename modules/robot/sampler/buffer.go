package sampler

import "sync"

// Sample is one number read from a component, timed where it was read.
type Sample struct {
	// Seq numbers every sample the sampler has kept, from 1, with no gaps.
	Seq uint64
	// TNs is when it was read, in nanoseconds since 1970 by the machine's clock.
	TNs int64
	// Signal is the index of its signal in the sampler's table.
	Signal int
	// Value is NaN when the component did not answer.
	Value float64
}

// Buffer keeps the newest samples, a fixed number of them, for the app to fetch from
// wherever it got to. The oldest are overwritten, and the app is told how many it
// missed.
type Buffer struct {
	mu      sync.Mutex
	samples []Sample
	next    uint64 // the sequence number the next sample gets
}

// NewBuffer keeps at most `capacity` samples; at least one.
func NewBuffer(capacity int) *Buffer {
	return &Buffer{samples: make([]Sample, max(capacity, 1)), next: 1}
}

// Add keeps a sample, numbering it.
func (b *Buffer) Add(tNs int64, signal int, value float64) {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.samples[b.next%uint64(len(b.samples))] = Sample{Seq: b.next, TNs: tNs, Signal: signal, Value: value}
	b.next++
}

// Since gives at most `most` samples kept after the one numbered `after`, oldest first,
// and how many after it were overwritten before they could be given.
func (b *Buffer) Since(after uint64, most int) (samples []Sample, dropped uint64) {
	b.mu.Lock()
	defer b.mu.Unlock()
	newest := b.next - 1
	if after >= newest {
		return nil, 0
	}
	oldest := uint64(1)
	if newest >= uint64(len(b.samples)) {
		oldest = newest - uint64(len(b.samples)) + 1
	}
	from := after + 1
	if from < oldest {
		dropped = oldest - from
		from = oldest
	}
	to := min(newest, from+uint64(max(most, 0))-1)
	if most <= 0 || to < from {
		return nil, dropped
	}
	samples = make([]Sample, 0, to-from+1)
	for seq := from; seq <= to; seq++ {
		samples = append(samples, b.samples[seq%uint64(len(b.samples))])
	}
	return samples, dropped
}

// Newest is the number of the newest sample kept, or 0 before any.
func (b *Buffer) Newest() uint64 {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.next - 1
}
