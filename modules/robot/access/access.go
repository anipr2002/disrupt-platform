// Package access gives Disrupt what viam-server's own API does not: the machine's log
// and its configuration file. Model disrupt:robot:access, a generic service.
//
// viam-server's API can neither read its log nor change its configuration; Viam's app
// does both through Viam's cloud. A machine that is reached directly on the network
// has neither, unless something beside viam-server serves them. This service does, to
// whoever can reach the machine with its API key, through DoCommand:
//
//	{"disrupt": "hello"}                          what it can serve, and why not
//	{"disrupt": "log", "after": n, "most": m}     the log's whole lines from byte n
//	{"disrupt": "read_config"}                    the configuration file's text
//	{"disrupt": "write_config", "text": "{…}"}    replaces it; viam-server applies it
//
// It finds viam-server's log and configuration where viam-server was told to keep
// them: the `-config` and `-log-file` arguments of the viam-server that runs this
// module, or the `VIAM_LOGFILE` variable. viam-server writes no log file unless told
// to. Attributes `config_file` and `log_file` name them instead, and `read_only`
// refuses every change. A configuration that takes its machine from Viam's cloud is
// never changed here, since the cloud would put its own back.
package access

import (
	"context"
	"errors"
	"fmt"
	"os"

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/resource"
	"go.viam.com/rdk/services/generic"
)

// Model is disrupt:robot:access.
var Model = resource.NewModel("disrupt", "robot", "access")

// Version is what this service can do, for the app to tell older ones apart.
const Version = 1

// MostRead is the most of the log one request gives back, in bytes.
const MostRead = 1 << 20

func init() {
	resource.RegisterService(generic.API, Model, resource.Registration[resource.Resource, *Config]{
		Constructor: New,
	})
}

// Config names the files to serve when viam-server's own arguments do not, and can
// refuse every change.
type Config struct {
	ConfigFile string `json:"config_file,omitempty"`
	LogFile    string `json:"log_file,omitempty"`
	ReadOnly   bool   `json:"read_only,omitempty"`
}

// Validate accepts any configuration: every attribute is optional.
func (c *Config) Validate(path string) ([]string, []string, error) {
	return nil, nil, nil
}

// Access serves the machine's log and configuration.
type Access struct {
	resource.Named
	resource.AlwaysRebuild
	resource.TriviallyCloseable

	files Files
}

// New finds the files to serve, from the attributes or else viam-server's arguments.
func New(
	ctx context.Context,
	deps resource.Dependencies,
	conf resource.Config,
	logger logging.Logger,
) (resource.Resource, error) {
	attributes, err := resource.NativeConfig[*Config](conf)
	if err != nil {
		return nil, err
	}
	args, argsErr := parentArgs()
	if argsErr != nil {
		logger.Debugw("cannot read viam-server's arguments", "error", argsErr)
	}
	files := Find(*attributes, args, os.Getenv("VIAM_LOGFILE"))
	logger.Infow("serving", "config", files.Config, "log", files.Log)
	return &Access{Named: conf.ResourceName().AsNamed(), files: files}, nil
}

// DoCommand answers the requests in the package's description.
func (a *Access) DoCommand(ctx context.Context, cmd map[string]interface{}) (map[string]interface{}, error) {
	switch cmd["disrupt"] {
	case "hello":
		return a.files.Hello(), nil
	case "log":
		after, ok := number(cmd["after"])
		if !ok {
			after = -1
		}
		most, ok := number(cmd["most"])
		if !ok || most <= 0 || most > MostRead {
			most = MostRead
		}
		return a.files.ReadLog(after, most)
	case "read_config":
		text, err := a.files.ReadConfig()
		if err != nil {
			return nil, err
		}
		return map[string]interface{}{"file": a.files.Config, "text": text}, nil
	case "write_config":
		text, ok := cmd["text"].(string)
		if !ok {
			return nil, errors.New(`write_config needs "text", the whole configuration`)
		}
		if err := a.files.WriteConfig(text); err != nil {
			return nil, err
		}
		return map[string]interface{}{"written": true}, nil
	default:
		return nil, fmt.Errorf(`unknown request %v; try {"disrupt": "hello"}`, cmd["disrupt"])
	}
}

// number reads a JSON number as a whole number; DoCommand carries every number as a
// float64.
func number(value interface{}) (int64, bool) {
	f, ok := value.(float64)
	if !ok || f != float64(int64(f)) {
		return 0, false
	}
	return int64(f), true
}
