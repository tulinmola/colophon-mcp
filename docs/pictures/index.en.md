---
title: Pictures
description: The picture on a machine's monitor, and a CPC's memory drawn as a picture in the layout it was written in.
order: 7
---

What a program shows is the one thing about it that only a picture tells. `monitor` answers with the picture on the machine's monitor, and `screen` draws a CPC's memory as a picture.

## The monitor

`monitor` answers with a PNG, beside the JSON that says which machine, at which tick, how large, and where the monitor's beam stands. The picture is cut and drawn as the emulator's command line draws its screenshots, so one written there and one shown here can be laid over each other pixel for pixel.

| Machine | Size | A pixel |
| --- | --- | --- |
| A CPC | 768 by 544 | A sample of the raster across, each line drawn twice |
| A Spectrum | 352 by 264 | A pixel of the raster |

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
{"handle": "cpc6128-1", "machine": "cpc6128", "tick": 10934129, "width": 768, "height": 544, "beam_x": 41, "beam_y": 0, "whole": true}
```

![A CPC 6128's monitor after PRINT 2+2: the start-up banner, Ready, the typed line, 4 and Ready again, in yellow on blue, inside a border of the same blue](monitor.png)

Each pixel's index in the PNG's palette is what the machine put on the cable: a CPC's hardware colour, 0 to 31, or a Spectrum's four bits of brightness and colour. The palette is the colour each stands for, so an agent that reads the file gets the machine's numbers back.

The rows go unfiltered, in `monitor`'s pictures and `screen`'s alike, as [the PNG specification](https://www.w3.org/TR/png-3/#12Filter-selection) calls "usually the most effective" for an indexed picture. The image data, inflated, is each line's filter byte, 0, then a byte for each pixel's index, so a client reads the numbers with zlib and a walk over the file's chunks, without a PNG library.

## Whole and partial pictures

The beam paints the picture as the machine runs. After a run by frames that ran all its frames the picture is whole. After any other run, a step, a call or typing, the lines above the beam are this frame's and those below it the frame's before; `whole` is false while the beam is partway through the picture.

A frame may also never end. [A CPC's 6845 gives HSYNC only where its character counter meets R2](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf), so one programmed with R0 below R2 gives none once its counter has come round. The Gate Array counts HSYNCs to begin and end its frame's sync, so it never begins one, or never ends the one it was giving. A run by frames then ends at its limit having run none, and the picture keeps what the frames before it painted.

## A CPC's memory

`screen` reads a CPC's memory as a picture, as [the player's screen panel](https://github.com/tulinmola/colophon-player/blob/main/docs/debugger/screen.en.md) reads it and with the same names for the three layouts:

| `reading` | The bytes laid out as |
| --- | --- |
| `video` | The CPC's video hardware reads the screen |
| `linear` | A flat buffer, line after line |
| `columns` | A buffer that runs down before across |

A sprite sheet, a font or a buffer built off the screen shows its shape when read in the layout it was written in. Whatever is not given is read from the machine as it stands: the start, the width and the height from the 6845, and the mode and the sixteen inks from the Gate Array. A picture is at most 128 bytes wide and 512 lines high, with at most 32 rasters to a character row, as many as R9 counts.

```json
{"name": "screen", "arguments": {"handle": "cpc6128-1"}}
```

```json
{"reading": "video", "base": "ram &C000", "width": 80, "height": 200, "rasters": 8, "mode": 1, "picture_width": 640, "picture_height": 400}
```

![The same frame drawn from memory by screen: the same text in yellow on blue, without the border](video.png)

A screen asked for nothing draws the memory the 6845 is displaying, at the scale `monitor` draws it, without the border. Read as a flat buffer, the same 16K comes apart, because the video hardware lays the lines of a character row 2K apart:

```json
{"name": "screen", "arguments": {"handle": "cpc6128-1", "reading": "linear"}}
```

```json
{"reading": "linear", "base": "ram &C000", "width": 80, "height": 200, "mode": 1, "picture_width": 640, "picture_height": 400}
```

![The same 16K read as a flat buffer: the text torn into eight bands, each holding one line of every character row](linear.png)

`screen` reads the RAM as the video hardware does, whatever ROM the processor sees over it, from a base given as a location. `video` reads the base 64K, and the others a 6128's second 64K as well, `ram &10000` to `ram &1FFFF`. Each pixel's index is its pen rather than a colour, so the pen a sprite's mask keeps clear stays one number in the file whatever ink it is given.

What the pictures leave out is on [the limits](../limits.en.md#pictures).
