//go:build !linux && !darwin

package access

import "errors"

// parentArgs cannot be read here; the attributes must name the files.
func parentArgs() ([]string, error) {
	return nil, errors.New("reading viam-server's arguments works only on Linux and macOS")
}
