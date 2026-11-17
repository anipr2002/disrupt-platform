package access

import (
	"os"

	"golang.org/x/sys/unix"
)

// parentArgs are the arguments of the process that started this one, viam-server.
func parentArgs() ([]string, error) {
	raw, err := unix.SysctlRaw("kern.procargs2", os.Getppid())
	if err != nil {
		return nil, err
	}
	return parseProcArgs(raw)
}
