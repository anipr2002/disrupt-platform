package sampler

import "testing"

func seqs(samples []Sample) []uint64 {
	out := make([]uint64, len(samples))
	for i, s := range samples {
		out[i] = s.Seq
	}
	return out
}

func equal(a, b []uint64) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func TestSinceShouldGiveEverySampleAfterTheOneAsked(t *testing.T) {
	b := NewBuffer(8)
	for i := 0; i < 5; i++ {
		b.Add(int64(i), 0, float64(i))
	}

	got, dropped := b.Since(2, 100)

	if !equal(seqs(got), []uint64{3, 4, 5}) || dropped != 0 {
		t.Fatalf("got %v, dropped %d", seqs(got), dropped)
	}
}

func TestSinceShouldGiveNothingWhenCaughtUp(t *testing.T) {
	b := NewBuffer(8)
	b.Add(1, 0, 1)

	got, dropped := b.Since(1, 100)

	if len(got) != 0 || dropped != 0 {
		t.Fatalf("got %v, dropped %d", seqs(got), dropped)
	}
}

func TestSinceShouldCountTheSamplesOverwrittenBeforeTheyWereFetched(t *testing.T) {
	b := NewBuffer(4)
	for i := 0; i < 10; i++ {
		b.Add(int64(i), 0, float64(i))
	}

	got, dropped := b.Since(0, 100)

	if !equal(seqs(got), []uint64{7, 8, 9, 10}) || dropped != 6 {
		t.Fatalf("got %v, dropped %d", seqs(got), dropped)
	}
}

func TestSinceShouldGiveAtMostTheNumberAskedOldestFirst(t *testing.T) {
	b := NewBuffer(16)
	for i := 0; i < 10; i++ {
		b.Add(int64(i), 0, float64(i))
	}

	got, _ := b.Since(0, 3)

	if !equal(seqs(got), []uint64{1, 2, 3}) {
		t.Fatalf("got %v", seqs(got))
	}
}

func TestSinceShouldKeepEachSamplesTimeAndValue(t *testing.T) {
	b := NewBuffer(4)
	b.Add(1_794_958_973_967_991_123, 2, 0.25)

	got, _ := b.Since(0, 1)

	if got[0].TNs != 1_794_958_973_967_991_123 || got[0].Signal != 2 || got[0].Value != 0.25 {
		t.Fatalf("got %+v", got[0])
	}
}
