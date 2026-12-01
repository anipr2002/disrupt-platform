package simhumanoid

import "sync"

// stopHooks are called whenever any humanoid arm in this process is stopped.
var stopHooks = struct {
	sync.Mutex
	next  int
	hooks map[int]func()
}{hooks: map[int]func(){}}

// OnArmStop calls `hook` whenever any humanoid arm in this process is stopped, as
// viam-server's StopAll stops every arm, after the arm has done what its own Stop does.
// Something in the same module that drives the arms, such as a simulated task, uses it to
// stop driving them, since a stop reaches arms and not the sensor that runs the task. It
// answers a function that stops calling `hook`.
func OnArmStop(hook func()) (remove func()) {
	stopHooks.Lock()
	defer stopHooks.Unlock()
	id := stopHooks.next
	stopHooks.next++
	stopHooks.hooks[id] = hook
	return func() {
		stopHooks.Lock()
		defer stopHooks.Unlock()
		delete(stopHooks.hooks, id)
	}
}

// armStopped calls every hook, outside the lock, so a hook may wait for a command that is
// still on its way to an arm.
func armStopped() {
	stopHooks.Lock()
	hooks := make([]func(), 0, len(stopHooks.hooks))
	for _, hook := range stopHooks.hooks {
		hooks = append(hooks, hook)
	}
	stopHooks.Unlock()
	for _, hook := range hooks {
		hook()
	}
}
