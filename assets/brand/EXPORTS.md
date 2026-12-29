# Brand export notes

Keep the original SVGs and GIFs intact. Regenerate the PNGs from the vectors:

- `icon.png`: render `icon.svg` at 512 x 512.
- `banner.png`: render `wordmark-16x9.svg` at 1920 x 1080, then crop to 1920 x 416 at (0, 326).

Use the transparent animation and white mark only over dark backgrounds.

Greeting artwork: `welcome.png` and `goodbye.png` are 1200 x 312 opaque
PNG strips based on `mark-white.svg`. The cursor and horizon use mint
(`#69e4b4`) for arrivals and amber (`#ffb573`) for departures. Keep the
text in the Matador card, not in the picture. See [greetings](../../docs/greetings.md).
