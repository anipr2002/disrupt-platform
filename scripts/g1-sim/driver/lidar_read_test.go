// A test of erh/viam-unitree's lidar reader, copied into that driver's package by
// setup.sh. It needs a cloud published on DDS, so test_driver.py runs it with one.

package main

import (
	"os"
	"sync"
	"sync/atomic"
	"testing"
)

// Disrupt asks the lidar camera for its point cloud (the Scene) and for a picture
// drawn from one (a camera panel) at the same moment. Before setup.sh's fix, both
// waited on the one DDS reader, the next scan woke both, one took it and the other
// failed at once with "take pointcloud2 timed out".
func TestLidarReadsAtOnceShouldAllArrive(t *testing.T) {
	topic := os.Getenv("DISRUPT_LIDAR_TOPIC")
	if topic == "" {
		t.Skip("run by scripts/g1-sim/test_driver.py, which publishes the cloud")
	}
	if err := InitDDS(0, os.Getenv("DISRUPT_DDS_INTERFACE")); err != nil {
		t.Fatal(err)
	}
	defer ShutdownDDS()
	lidar, err := NewLidarClient(topic)
	if err != nil {
		t.Fatal(err)
	}
	defer lidar.Close()
	// The first waits out discovery, which takes longer than a read's two seconds.
	for i := 0; ; i++ {
		if _, err := lidar.Read(2000); err == nil {
			break
		} else if i == 4 {
			t.Fatalf("no cloud arrived on %s: %v", topic, err)
		}
	}

	const readers, reads = 2, 20
	var failed atomic.Int32
	var last atomic.Value
	var wg sync.WaitGroup
	for range readers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for range reads {
				if _, err := lidar.Read(2000); err != nil {
					failed.Add(1)
					last.Store(err.Error())
				}
			}
		}()
	}
	wg.Wait()
	if n := failed.Load(); n > 0 {
		t.Errorf("%d of %d reads made at once failed, the last with %q", n, readers*reads, last.Load())
	}
}
