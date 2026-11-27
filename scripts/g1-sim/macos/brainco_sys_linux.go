package main

import "golang.org/x/sys/unix"

const (
	termiosGet      = unix.TCGETS
	termiosSet      = unix.TCSETS
	cflagBaud460800 = unix.B460800
	speedBaud460800 = unix.B460800
)

func flushSerial(fd int) { _ = unix.IoctlSetInt(fd, unix.TCFLSH, unix.TCIOFLUSH) }
