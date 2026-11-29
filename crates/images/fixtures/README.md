# Pictures as OpenCV shows them

`reference.bin` holds small pictures in every raw encoding the crate reads, and JPEG, PNG
and WebP files, each beside what OpenCV 4.12 shows for it; `reference.json` lists them
with their offsets in `reference.bin` and what a message would say about them. `make.py`
made both, and its comment says which OpenCV call each encoding is checked against. To
make them again (only after a deliberate change to what they check):

```bash
cd crates/images/fixtures
uv run --with opencv-python-headless==4.12.0.88 --with numpy python -I make.py
```

The pictures are random values with a fixed seed, at odd sizes where OpenCV allows them,
so every arithmetic path and edge is reached; a few values are set by hand (the ends of
the depth range, NaN and the infinities).
