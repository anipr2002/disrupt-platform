package main

import "golang.org/x/sys/unix"

// macOS keeps the speed out of Cflag and takes it as a number.
const (
	termiosGet      = unix.TIOCGETA
	termiosSet      = unix.TIOCSETA
	cflagBaud460800 = 0
	speedBaud460800 = 460800
)

// 3 is FREAD|FWRITE from sys/fcntl.h.
func flushSerial(fd int) { _ = unix.IoctlSetPointerInt(fd, unix.TIOCFLUSH, 3) }
