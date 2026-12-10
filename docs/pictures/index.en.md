---
title: Pictures
description: The picture on a machine's monitor, whole or partway through a frame, and a CPC's memory drawn as a picture in the layout it was written in.
order: 7
---

What a program shows is the one thing about it that only a picture tells. `monitor` takes a screenshot of the machine's monitor, and `screen` draws a CPC's memory as a picture.

## The monitor

`monitor` answers with a PNG, and with JSON that says which machine, at which tick, how large, and where the monitor's beam is. The picture is cropped and drawn as the emulator's command line draws its screenshots, so the two can be laid over each other pixel for pixel.

| Machine | Size | How it is drawn |
| --- | --- | --- |
| A CPC | 768 by 544 | 768 samples of each line, and each line drawn as 2 rows |
| A Spectrum | 352 by 264 | One pixel for each pixel the ULA sends |

`beam_x` and `beam_y` say where the beam is: `beam_x` in samples from the left, `beam_y` in lines from the top. Both count on the monitor's whole raster, of which the picture is a crop:

| Machine | The picture's first sample and line | So `beam_y` 174 is |
| --- | --- | --- |
| A CPC | Sample 208 of line 34 | Row 280 |
| `spectrum48` | Sample 72 of line 24 | Row 150 |
| `spectrumplus2` | Sample 82 of line 23 | Row 151 |

Open a 6128, type `PRINT 2+2` and take a screenshot:

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT 2+2\n"}}
```

```json
{"name": "monitor", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "handle": "cpc6128-1",
  "machine": "cpc6128",
  "tick": 10934129,
  "width": 768,
  "height": 544,
  "beam_x": 41,
  "beam_y": 0,
  "whole": true
}
```

![A CPC 6128's monitor after PRINT 2+2: the start-up message, Ready, the typed line, 4 and Ready again, in yellow on blue, inside a border of the same blue](monitor.png)

### Colours as the machine's numbers

Each pixel's index in the PNG's palette is what the machine sent to the monitor: a CPC's hardware colour, 0 to 31, or a Spectrum's 4 bits of brightness and colour. The palette gives the colour each index stands for. So an agent that reads the file gets the machine's own numbers back.

The rows are not filtered, in `monitor`'s pictures and `screen`'s alike. [The PNG specification](https://www.w3.org/TR/png-3/#12Filter-selection) calls this "usually the most effective" for a picture with a palette. Inflated with zlib, the image data is each line's filter byte, 0, then 1 byte for each pixel's index. So a client can read the numbers by walking the file's chunks and inflating, without a PNG library.

## Drawing a CPC's memory

`screen` draws a CPC's memory as a picture, as [the player's screen panel](https://github.com/tulinmola/colophon-player/blob/main/docs/debugger/screen.en.md) does, and uses the same names for its three layouts:

| `reading` | The bytes laid out as |
| --- | --- |
| `video` | The CPC's video hardware reads the screen |
| `linear` | A flat buffer, line after line |
| `columns` | A buffer that runs down before across |

A sprite sheet, a font, or a buffer built off the screen shows its shape when read in the layout it was written in. What a request does not give is read from the machine as it is: the start, the width and the height from the 6845, and the mode and the 16 inks from the Gate Array.

Asked for nothing, `screen` draws the memory the 6845 displays, at the scale `monitor` draws it, without the border:

```json
{"name": "screen", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "reading": "video",
  "base": "ram &C000",
  "width": 80,
  "height": 200,
  "rasters": 8,
  "mode": 1,
  "picture_width": 640,
  "picture_height": 400
}
```

`base` is where the picture starts in memory, `width` is in bytes and `height` in lines, and `rasters` is the number of lines in a character row.

![The same frame drawn from memory by screen: the same text in yellow on blue, without the border](video.png)

Read as a flat buffer, the same 16K comes apart, because the video hardware lays the lines of a character row 2K apart:

```json
{"name": "screen", "arguments": {"handle": "cpc6128-1", "reading": "linear"}}
```

```json
{
  "reading": "linear",
  "base": "ram &C000",
  "width": 80,
  "height": 200,
  "mode": 1,
  "picture_width": 640,
  "picture_height": 400
}
```

![The same 16K read as a flat buffer: the text torn into eight bands, each holding one line of every character row](linear.png)

`screen` reads the RAM as the video hardware does, whatever ROM the processor sees over it, from a base given as a location. `video` reads the base 64K. The other layouts also read a 6128's second 64K, `ram &10000` to `ram &1FFFF`.

Each pixel's index is its pen rather than its colour. So the pen that a sprite's mask keeps clear stays one number in the file, whatever ink it is given.

A picture is at most 128 bytes wide and 512 lines high, with at most 32 lines to a character row, as many as R9 counts.

## Whole and partial pictures

The beam paints the picture as the machine runs. After a run by frames that ran all its frames, the picture is whole. After any other run, a step, a call or typing, the beam may be partway down: the lines above it are from this frame, and the lines below it from the frame before. `whole` is then false.

Here BASIC's `INK 0,0` makes pen 0, the paper, black. The border has a colour of its own, and stays blue. The run stops when the firmware sends the Gate Array the new colour, `&54`, with the beam near the top of a frame. 40000 ticks later, the beam is partway down:

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "INK 0,0"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 50, "keys": ["RETURN"], "until": [{"out": "&7F00", "mask": "&C000", "value": "&54"}]}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "ticks": 40000}}
```

```json
{"name": "monitor", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "beam_x": 104,
  "beam_y": 174,
  "whole": false
}
```

![The monitor partway through a frame: above the beam the paper is already black, below it the paper is still the frame before's blue. The border is blue throughout](partial.png)

### A frame that never ends

A program can set a CPC's 6845 so that no frame ends. [The 6845 gives a line's sync only where its character counter meets R2](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf), so with R0 below R2 it gives none once its counter has come round. The Gate Array counts those syncs to begin and end the frame's, so it never begins one, or never ends the one it was giving.

A run by frames then ends at its limit having completed no frame, and the picture keeps what the earlier frames painted.

What the pictures leave out is on [the limits](../limits.en.md#pictures).
