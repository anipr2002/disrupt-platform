#!/bin/sh
# Builds the spike, and starts or stops its two viam-servers, each by the PID it was
# started with (never by name: other work on this computer runs viam-servers too).
#
#   ./run.sh build
#   ./run.sh start plan|stop     plan: fake arms on 18098; stop: slow arms on 18099
#   ./run.sh halt plan|stop
set -eu
cd "$(dirname "$0")"
mkdir -p bin run
case "$1" in
build)
  go build -o bin/slowarm-module ./cmd/slowarm-module
  go build -o bin/probe ./cmd/probe
  ;;
start)
  config="machines/$2.json"
  if [ "$2" = stop ]; then
    sed "s#@MODULE@#$(pwd)/bin/slowarm-module#" machines/stop.template.json > run/stop.json
    config=run/stop.json
  fi
  "${VIAM_SERVER:-viam-server}" -config "$config" -log-file "run/$2.log" > "run/$2.out" 2>&1 &
  echo $! > "run/$2.pid"
  echo "viam-server for $2 is PID $(cat "run/$2.pid")"
  ;;
halt)
  pid=$(cat "run/$2.pid")
  kill "$pid"
  while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
  rm "run/$2.pid"
  echo "viam-server PID $pid has stopped"
  ;;
esac
