package clockcamera

import (
	"bytes"
	"context"
	"image/jpeg"
	"testing"
	"time"

	"go.viam.com/rdk/components/camera"
)

func TestReadShouldGiveBackTheTimeDrawn(t *testing.T) {
	at := time.UnixMilli(1_794_958_973_967)

	ms, ok := Read(Draw(at, 640, 480))

	if !ok || ms != at.UnixMilli() {
		t.Fatalf("read %d (check %v), want %d", ms, ok, at.UnixMilli())
	}
}

func TestReadShouldRefuseAPictureWhoseCheckDoesNotMatch(t *testing.T) {
	img := Draw(time.UnixMilli(1_794_958_973_967), 640, 480)
	// The last cell is the check's lowest bit: turned over, the check fails.
	last := cell(Rows*Columns-1, 640, 480)
	for y := last.Min.Y; y < last.Max.Y; y++ {
		for x := last.Min.X; x < last.Max.X; x++ {
			img.Pix[y*img.Stride+x] ^= 0xff
		}
	}

	if _, ok := Read(img); ok {
		t.Fatal("a picture read wrongly was taken for a time")
	}
}

func TestImagesShouldAnswerWithAJPEGOfTheTimeItWasTakenAndThatTimeAsItsCapture(t *testing.T) {
	at := time.UnixMilli(1_794_958_973_967)
	c := New(camera.Named("clock"), Config{Width: 320, Height: 240}, func() time.Time { return at })

	images, meta, err := c.Images(context.Background(), nil, nil)
	if err != nil || len(images) != 1 {
		t.Fatalf("got %d pictures, %v", len(images), err)
	}
	raw, err := images[0].Bytes(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	decoded, err := jpeg.Decode(bytes.NewReader(raw))
	if err != nil {
		t.Fatal(err)
	}
	ms, ok := Read(decoded)

	if !ok || ms != at.UnixMilli() || !meta.CapturedAt.Equal(at) {
		t.Fatalf("read %d (check %v), captured at %v; want %v", ms, ok, meta.CapturedAt, at)
	}
	if images[0].MimeType() != "image/jpeg" {
		t.Fatalf("mime %q", images[0].MimeType())
	}
}

func TestImagesShouldAnswerLatencyAfterThePictureIsTaken(t *testing.T) {
	c := New(camera.Named("clock"), Config{Width: 96, Height: 64, LatencyMS: 40}, time.Now)

	asked := time.Now()
	_, meta, err := c.Images(context.Background(), nil, nil)
	answered := time.Now()

	if err != nil {
		t.Fatal(err)
	}
	if held := answered.Sub(meta.CapturedAt); held < 40*time.Millisecond {
		t.Fatalf("answered %v after the picture was taken, want at least 40 ms", held)
	}
	if meta.CapturedAt.Before(asked) {
		t.Fatalf("taken %v before it was asked for", asked.Sub(meta.CapturedAt))
	}
}

func TestValidateShouldRefuseAPictureTooSmallForItsCode(t *testing.T) {
	_, _, err := (&Config{Width: 20, Height: 20}).Validate("")

	if err == nil {
		t.Fatal("a 20 × 20 picture was accepted")
	}
}
