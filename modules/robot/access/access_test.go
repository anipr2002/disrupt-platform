package access

import (
	"context"
	"encoding/binary"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func write(t *testing.T, path, text string) {
	t.Helper()
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func files(t *testing.T, config, log string) Files {
	t.Helper()
	dir := t.TempDir()
	f := Files{Config: filepath.Join(dir, "viam.json"), Log: filepath.Join(dir, "viam.log")}
	write(t, f.Config, config)
	write(t, f.Log, log)
	return f
}

func hello(t *testing.T, f Files) map[string]interface{} {
	t.Helper()
	said, ok := f.Hello()["disrupt"].(map[string]interface{})
	if !ok {
		t.Fatalf("hello said %v", f.Hello())
	}
	return said
}

func TestFindShouldTakeTheFilesFromViamServersArguments(t *testing.T) {
	f := Find(Config{}, []string{"viam-server", "-config", "/etc/viam.json", "--log-file=/var/log/viam.log"}, "")

	if f.Config != "/etc/viam.json" || f.Log != "/var/log/viam.log" {
		t.Fatalf("found %+v", f)
	}
}

func TestFindShouldPreferTheAttributes(t *testing.T) {
	f := Find(Config{ConfigFile: "/a.json", LogFile: "/a.log"}, []string{"viam-server", "-config", "/b.json"}, "/c.log")

	if f.Config != "/a.json" || f.Log != "/a.log" {
		t.Fatalf("found %+v", f)
	}
}

func TestFindShouldTakeTheLogFromTheEnvironmentWhenNoArgumentNamesOne(t *testing.T) {
	f := Find(Config{}, []string{"viam-server", "-config=/etc/viam.json"}, "/var/log/env.log")

	if f.Log != "/var/log/env.log" {
		t.Fatalf("found %+v", f)
	}
}

func TestFlagValueShouldIgnoreAFlagWhoseNameOnlyStartsTheSame(t *testing.T) {
	if got := flagValue([]string{"-configuration", "/x"}, "config"); got != "" {
		t.Fatalf("got %q", got)
	}
}

func TestParseProcArgsShouldReadTheArgumentsAndLeaveOutTheEnvironment(t *testing.T) {
	raw := binary.LittleEndian.AppendUint32(nil, 3)
	raw = append(raw, "/opt/homebrew/bin/viam-server\x00\x00\x00\x00viam-server\x00-config\x00/etc/viam.json\x00HOME=/x\x00"...)

	args, err := parseProcArgs(raw)

	if err != nil || strings.Join(args, " ") != "viam-server -config /etc/viam.json" {
		t.Fatalf("args %q, err %v", args, err)
	}
}

func TestParseProcArgsShouldRefuseTooFewArguments(t *testing.T) {
	raw := binary.LittleEndian.AppendUint32(nil, 5)
	raw = append(raw, "/bin/x\x00x\x00"...)

	if _, err := parseProcArgs(raw); err == nil {
		t.Fatal("five arguments were promised and one was there")
	}
}

func TestHelloShouldSayBothFilesCanBeServedAndChanged(t *testing.T) {
	f := files(t, `{"components":[]}`, "")

	said := hello(t, f)

	if said["version"] != Version || said["config_file"] != f.Config || said["log_file"] != f.Log ||
		said["editable"] != true || said["log_problem"] != nil || said["config_problem"] != nil {
		t.Fatalf("said %v", said)
	}
}

func TestHelloShouldSayWhyThereIsNoLogWhenViamServerWritesNone(t *testing.T) {
	f := files(t, `{}`, "")
	f.Log = ""

	said := hello(t, f)

	if problem, _ := said["log_problem"].(string); !strings.Contains(problem, "-log-file") {
		t.Fatalf("said %v", said)
	}
}

func TestHelloShouldRefuseChangesToAMachineConfiguredInViamsCloud(t *testing.T) {
	f := files(t, `{"cloud":{"id":"x","secret":"y"}}`, "")

	said := hello(t, f)

	if said["editable"] != false || !strings.Contains(said["edit_problem"].(string), "Viam's cloud") {
		t.Fatalf("said %v", said)
	}
}

func TestReadLogShouldGiveWholeLinesAndWhereToGoOn(t *testing.T) {
	f := files(t, `{}`, "one\ntwo\nthr")

	got, err := f.ReadLog(0, MostRead)

	if err != nil || got["lines"] != "one\ntwo\n" || got["next"] != int64(8) {
		t.Fatalf("got %v, err %v", got, err)
	}
}

func TestReadLogShouldGoOnFromWhereItStopped(t *testing.T) {
	f := files(t, `{}`, "one\ntwo\nthree\n")

	got, err := f.ReadLog(8, MostRead)

	if err != nil || got["lines"] != "three\n" || got["next"] != int64(14) {
		t.Fatalf("got %v, err %v", got, err)
	}
}

func TestReadLogShouldStartAtTheNewestWholeLineOfALongLog(t *testing.T) {
	long := strings.Repeat("old line\n", FirstLook/9+10) + "newest\n"
	f := files(t, `{}`, long)

	got, err := f.ReadLog(-1, MostRead)

	lines, _ := got["lines"].(string)
	if err != nil || !strings.HasSuffix(lines, "old line\nnewest\n") || !strings.HasPrefix(lines, "old line\n") {
		t.Fatalf("lines start %q, err %v", lines[:20], err)
	}
	if got["next"] != int64(len(long)) {
		t.Fatalf("next %v, size %d", got["next"], len(long))
	}
}

func TestReadLogShouldStartAgainWhenTheFileWasRotated(t *testing.T) {
	f := files(t, `{}`, "fresh\n")

	got, err := f.ReadLog(1000, MostRead)

	if err != nil || got["lines"] != "fresh\n" {
		t.Fatalf("got %v, err %v", got, err)
	}
}

func TestReadLogShouldGiveALineLongerThanTheLimitInParts(t *testing.T) {
	f := files(t, `{}`, "abcdefghij")

	got, err := f.ReadLog(0, 4)

	if err != nil || got["lines"] != "abcd" || got["next"] != int64(4) {
		t.Fatalf("got %v, err %v", got, err)
	}
}

func TestWriteConfigShouldReplaceTheFile(t *testing.T) {
	f := files(t, `{}`, "")

	if err := f.WriteConfig(`{"components":[]}`); err != nil {
		t.Fatal(err)
	}

	if text, _ := f.ReadConfig(); text != `{"components":[]}` {
		t.Fatalf("file holds %q", text)
	}
}

func TestWriteConfigShouldRefuseWhatIsNotAConfiguration(t *testing.T) {
	f := files(t, `{}`, "")

	if err := f.WriteConfig(`{ nope`); err == nil {
		t.Fatal("wrote what is not JSON")
	}
	if text, _ := f.ReadConfig(); text != `{}` {
		t.Fatalf("file holds %q", text)
	}
}

func TestWriteConfigShouldRefuseEveryChangeWhenReadOnly(t *testing.T) {
	f := files(t, `{}`, "")
	f.ReadOnly = true

	if err := f.WriteConfig(`{"components":[]}`); err == nil || !strings.Contains(err.Error(), "read only") {
		t.Fatalf("err %v", err)
	}
}

func TestWriteConfigShouldRefuseAMachineConfiguredInViamsCloud(t *testing.T) {
	f := files(t, `{"cloud":{"id":"x"}}`, "")

	if err := f.WriteConfig(`{}`); err == nil {
		t.Fatal("changed a machine Viam's cloud configures")
	}
}

func TestDoCommandShouldAnswerHelloAndRefuseWhatItDoesNotKnow(t *testing.T) {
	a := &Access{files: files(t, `{}`, "")}

	if _, err := a.DoCommand(context.Background(), map[string]interface{}{"disrupt": "hello"}); err != nil {
		t.Fatal(err)
	}
	if _, err := a.DoCommand(context.Background(), map[string]interface{}{"disrupt": "dance"}); err == nil {
		t.Fatal("answered a request it does not know")
	}
}

func TestDoCommandShouldReadTheLogFromTheOffsetAsked(t *testing.T) {
	a := &Access{files: files(t, `{}`, "one\ntwo\n")}

	got, err := a.DoCommand(context.Background(), map[string]interface{}{"disrupt": "log", "after": 4.0})

	if err != nil || got["lines"] != "two\n" {
		t.Fatalf("got %v, err %v", got, err)
	}
}
