package access

import (
	"bytes"
	"fmt"
	"os"
)

// parentArgs are the arguments of the process that started this one, viam-server:
// /proc gives them separated by zero bytes, the program's name first.
func parentArgs() ([]string, error) {
	raw, err := os.ReadFile(fmt.Sprintf("/proc/%d/cmdline", os.Getppid()))
	if err != nil {
		return nil, err
	}
	parts := bytes.Split(bytes.TrimRight(raw, "\x00"), []byte{0})
	args := make([]string, 0, len(parts))
	for _, part := range parts {
		args = append(args, string(part))
	}
	return args, nil
}
