package access

import (
	"bytes"
	"encoding/binary"
	"errors"
)

// parseProcArgs reads the arguments out of what macOS's `kern.procargs2` gives for a
// process: the count of arguments as a 32-bit number, the program's path, padding,
// then the arguments one after another, each ending in a zero byte, then its
// environment, which is left out.
func parseProcArgs(raw []byte) ([]string, error) {
	if len(raw) < 4 {
		return nil, errors.New("too short to hold a process's arguments")
	}
	count := int(binary.LittleEndian.Uint32(raw[:4]))
	rest := raw[4:]
	// The program's path, then the zero bytes that pad it.
	end := bytes.IndexByte(rest, 0)
	if end < 0 {
		return nil, errors.New("no end to the program's path")
	}
	rest = bytes.TrimLeft(rest[end:], "\x00")
	args := make([]string, 0, count)
	for len(args) < count {
		end := bytes.IndexByte(rest, 0)
		if end < 0 {
			return nil, errors.New("fewer arguments than the count says")
		}
		args = append(args, string(rest[:end]))
		rest = rest[end+1:]
	}
	return args, nil
}
