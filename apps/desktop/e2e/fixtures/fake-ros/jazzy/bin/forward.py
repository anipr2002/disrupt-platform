"""Forwards 127.0.0.1:<port:=N> to the ROS containers' foxglove_bridge, and says it
listens as foxglove_bridge does, so Disrupt's bridge starter takes it for one."""

import asyncio
import os
import signal
import sys

TARGET = int(os.environ.get("DISRUPT_FAKE_ROS_TARGET", "18765"))


async def pipe(reader, writer):
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
    except ConnectionError:
        pass
    finally:
        writer.close()


async def serve(client_reader, client_writer):
    try:
        reader, writer = await asyncio.open_connection("127.0.0.1", TARGET)
    except OSError:
        client_writer.close()
        return
    await asyncio.gather(pipe(client_reader, writer), pipe(reader, client_writer))


async def main():
    port = next(int(a.split(":=", 1)[1]) for a in sys.argv if a.startswith("port:="))
    server = await asyncio.start_server(serve, "127.0.0.1", port)
    print(f"[INFO] [0.0] [foxglove_bridge]: Server listening on port {port}", flush=True)
    stop = asyncio.Event()
    asyncio.get_running_loop().add_signal_handler(signal.SIGTERM, stop.set)
    async with server:
        await stop.wait()


asyncio.run(main())
