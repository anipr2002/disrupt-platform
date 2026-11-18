# Spike: viam-server's vision services

Throwaway. Not product code. Asks a stock viam-server's vision services what they
return, how long each call takes, and whether `CaptureAllFromCamera` pairs its results
with the picture it returns. Findings: `docs/learnings.md`, 2026-11-18, "viam-server's
vision services".

Talks raw gRPC through Viam's Go API types, so what it prints is what viam-server
sends, not what an SDK makes of it. Builds against the same module cache as
`modules/robot`, with no network:

    GOFLAGS=-mod=mod GOPROXY=off go run . shapes shapes.png   # the fixture picture
    viam-server -config machine.json                         # from this folder
    GOFLAGS=-mod=mod GOPROXY=off go run . probe localhost:18096

`machine.json` also asks for models stock viam-server does not have
(`obstacles_pointcloud`, `tflite_cpu`), to see how it says so.
