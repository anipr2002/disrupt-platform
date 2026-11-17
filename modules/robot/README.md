# Disrupt's module for viam-server

Runs beside a stock viam-server, for what its own API and fakes cannot do. So far it
holds one model.

## `disrupt:sim:encoder`

An encoder on a simulated motor. Put it under an encoded `gpio` motor on a fake board,
watching the same pins, and viam-server's own control loop, auto-tune included, drives
something that moves, with no hardware. viam-server 1.16.0's own fake encoder never
counts while its motor runs, so nothing else will do.

```json
{
  "modules": [{ "type": "local", "name": "disrupt", "executable_path": "/path/to/disrupt-robot" }],
  "components": [
    { "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" },
    { "name": "enc1", "api": "rdk:component:encoder", "model": "disrupt:sim:encoder",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "ticks_per_rotation": 1000, "max_rpm": 120,
        "time_constant_ms": 80, "delay_ms": 5, "deadband": 0.05, "noise_rpm": 0 } },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "encoder": "enc1", "ticks_per_rotation": 1000, "max_rpm": 120,
        "control_parameters": { "p": 0.09, "i": 0.6, "d": 0 } } }
  ]
}
```

| Attribute | Meaning |
|---|---|
| `board`, `pins.dir`, `pins.pwm` | The board and pins the motor drives; the same as the motor's own |
| `ticks_per_rotation` | Ticks the encoder counts a turn; give the motor the same |
| `max_rpm` | The speed the motor settles at on full power |
| `time_constant_ms` | How long it takes to cover 63 % of a change of speed |
| `delay_ms` | Dead time between power applied and the motor answering |
| `deadband` | Power, from 0 to 1, below which the motor does not turn |
| `noise_rpm` | Standard deviation of the speed's noise |
| `seed` | Seeds the noise, so a run can be repeated |

`DoCommand {"state": true}` answers with what an encoder cannot say: the power
reaching the motor, its true speed and how far it has turned.

## Building and testing

```sh
go build -o ../../target/robot-module/disrupt-robot .
go test ./... && go vet ./...
```

The tests in `crates/machine` and the end-to-end tests build it themselves.

## Licence

Viam's module SDK, which this links, is AGPL-3.0, so the module is to be published
as open source under the AGPL (see `docs/plan.md`). The licence file is added when it
is published.
