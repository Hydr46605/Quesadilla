# Brand export notes

Keep the original SVGs and GIFs intact. Regenerate the PNGs from the vectors:

- `icon.png`: render `icon.svg` at 512 x 512.
- `banner.png`: render `wordmark-16x9.svg` at 1920 x 1080, then crop to 1920 x 416 at (0, 326).

Use the transparent animation and white mark only over dark backgrounds.

Run `python assets/brand/scenes.py` with Pillow and CairoSVG to reproduce
the four 1200 x 312 grayscale PNGs. The script extracts the cursor from
`mark-white.svg` and renders a 400 x 104 pixel scene at triple scale.
These tools are for exporting art only. Neither Python nor a renderer is
needed by the bot.

| Scene | Matador picture key setting |
| --- | --- |
| [Route map](help.png) | `MATADOR_HELP_PICTURE` |
| [Signal](ping.png) | `MATADOR_PING_PICTURE` |
| [Doorway](welcome.png) | `MATADOR_WELCOME_PICTURE` |
| [Moonrise](goodbye.png) | `MATADOR_GOODBYE_PICTURE` |

Keep all text in the native card. Supply existing keys, not paths or URLs.
See [greetings](../../docs/greetings.md) for the fallback behavior.
