package access

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
)

// FirstLook is how much of the end of the log the first request reads, in bytes, so
// the app opens on the newest entries without reading a long log from its start.
const FirstLook = 256 << 10

// Files are the machine's configuration and log files, as this service serves them.
type Files struct {
	// Config is the configuration file viam-server reads; empty when not known.
	Config string
	// Log is the file viam-server writes its log to; empty when it writes none.
	Log string
	// ReadOnly refuses every change to the configuration.
	ReadOnly bool
}

// Find names the files from the attributes, else the `-config` and `-log-file`
// arguments of viam-server, `args`, else `envLog`, the `VIAM_LOGFILE` it was given.
func Find(attributes Config, args []string, envLog string) Files {
	return Files{
		Config:   first(attributes.ConfigFile, flagValue(args, "config")),
		Log:      first(attributes.LogFile, flagValue(args, "log-file"), envLog),
		ReadOnly: attributes.ReadOnly,
	}
}

func first(values ...string) string {
	for _, value := range values {
		if value != "" {
			return value
		}
	}
	return ""
}

// flagValue is the value of the flag `name` in `args`, written as Go's flag package
// takes it: `-name value`, `--name value`, `-name=value` or `--name=value`.
func flagValue(args []string, name string) string {
	for at, arg := range args {
		trimmed := strings.TrimPrefix(strings.TrimPrefix(arg, "-"), "-")
		if trimmed == arg {
			continue
		}
		if trimmed == name && at+1 < len(args) {
			return args[at+1]
		}
		if value, ok := strings.CutPrefix(trimmed, name+"="); ok {
			return value
		}
	}
	return ""
}

// Hello says what this service can serve, and why not when it cannot: under
// "disrupt", the version, the files, and whether the configuration can be changed.
func (f Files) Hello() map[string]interface{} {
	var logProblem, configProblem, editProblem interface{}
	if problem := f.logProblem(); problem != "" {
		logProblem = problem
	}
	_, readErr := f.ReadConfig()
	if readErr != nil {
		configProblem = readErr.Error()
	}
	if err := f.editable(); err != nil {
		editProblem = err.Error()
	}
	return map[string]interface{}{
		"disrupt": map[string]interface{}{
			"version":        Version,
			"log_file":       orNil(f.Log),
			"log_problem":    logProblem,
			"config_file":    orNil(f.Config),
			"config_problem": configProblem,
			"editable":       editProblem == nil,
			"edit_problem":   editProblem,
		},
	}
}

func orNil(text string) interface{} {
	if text == "" {
		return nil
	}
	return text
}

func (f Files) logProblem() string {
	if f.Log == "" {
		return "viam-server writes no log file: start it with -log-file, or name the file in this service's log_file"
	}
	if !filepath.IsAbs(f.Log) {
		return fmt.Sprintf("the log file %s is not a full path; name it in this service's log_file", f.Log)
	}
	if _, err := os.Stat(f.Log); err != nil {
		return err.Error()
	}
	return ""
}

// ReadLog gives the log's whole lines from byte `after`, at most `most` bytes of
// them, and where to start next time. A negative `after`, or one past the file's end
// because the file was rotated, starts at the newest FirstLook bytes instead, from the
// first whole line there.
func (f Files) ReadLog(after, most int64) (map[string]interface{}, error) {
	if problem := f.logProblem(); problem != "" {
		return nil, errors.New(problem)
	}
	file, err := os.Open(f.Log)
	if err != nil {
		return nil, err
	}
	defer file.Close()
	info, err := file.Stat()
	if err != nil {
		return nil, err
	}
	size := info.Size()
	start, fresh := after, after < 0 || after > size
	if fresh {
		start = max(0, size-FirstLook)
	}
	buf := make([]byte, min(most, size-start))
	if _, err := file.ReadAt(buf, start); err != nil && !errors.Is(err, io.EOF) {
		return nil, err
	}
	// Starting inside the file, the first line is a part of one: leave it out.
	skipped := 0
	if fresh && start > 0 {
		newline := bytes.IndexByte(buf, '\n')
		if newline < 0 {
			return map[string]interface{}{"lines": "", "next": size, "size": size}, nil
		}
		skipped = newline + 1
	}
	whole := buf[skipped:]
	if end := bytes.LastIndexByte(whole, '\n'); end >= 0 {
		whole = whole[:end+1]
	} else if int64(len(buf)) < most {
		// The last line is still being written; it comes next time.
		whole = whole[:0]
	}
	// A line longer than `most` would never end; it is given in parts.
	return map[string]interface{}{
		"lines": string(whole),
		"next":  start + int64(skipped) + int64(len(whole)),
		"size":  size,
	}, nil
}

// ReadConfig gives the configuration file's text.
func (f Files) ReadConfig() (string, error) {
	if f.Config == "" {
		return "", errors.New("cannot tell which configuration file viam-server reads; name it in this service's config_file")
	}
	if !filepath.IsAbs(f.Config) {
		return "", fmt.Errorf("the configuration file %s is not a full path; name it in this service's config_file", f.Config)
	}
	text, err := os.ReadFile(f.Config)
	if err != nil {
		return "", err
	}
	return string(text), nil
}

// editable is nil when the configuration can be changed here, else why not.
func (f Files) editable() error {
	text, err := f.ReadConfig()
	if err != nil {
		return err
	}
	if f.ReadOnly {
		return errors.New("this machine's configuration is read only here: its access service is set read_only")
	}
	if fromCloud(text) {
		return errors.New("this machine takes its configuration from Viam's cloud; change it in Viam's app")
	}
	file, err := os.OpenFile(f.Config, os.O_WRONLY, 0)
	if err != nil {
		return err
	}
	return file.Close()
}

// fromCloud is whether a configuration only says how to reach Viam's cloud, which then
// gives the machine its real configuration.
func fromCloud(text string) bool {
	var config map[string]interface{}
	if json.Unmarshal([]byte(text), &config) != nil {
		return false
	}
	_, cloud := config["cloud"]
	return cloud
}

// WriteConfig replaces the configuration with `text`, which viam-server notices and
// applies by itself.
func (f Files) WriteConfig(text string) error {
	if err := f.editable(); err != nil {
		return err
	}
	var config map[string]interface{}
	if err := json.Unmarshal([]byte(text), &config); err != nil {
		return fmt.Errorf("not a configuration: %w", err)
	}
	if fromCloud(text) {
		return errors.New("a configuration that hands the machine to Viam's cloud is set up in Viam's app, not here")
	}
	info, err := os.Stat(f.Config)
	if err != nil {
		return err
	}
	return os.WriteFile(f.Config, []byte(text), info.Mode().Perm())
}
