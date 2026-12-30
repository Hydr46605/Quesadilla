# Brand export notes

Keep the original SVGs and GIFs intact. Regenerate the PNGs from the vectors:

- `icon.png`: render `icon.svg` at 512 x 512.
- `banner.png`: render `wordmark-16x9.svg` at 1920 x 1080, then crop to 1920 x 416 at (0, 326).

Use the transparent animation and white mark only over dark backgrounds.

Run `python assets/brand/scenes.py` with Python 3.10+, Pillow and CairoSVG
to reproduce the 1200 x 312 monochrome scenes. The script extracts the
cursor from `mark-white.svg`, adds two eyes and renders the architecture
on a 600 x 156 grid. The lighting uses a coarser 300 x 78 dither grid.
These tools are not needed by the bot.

The transparent [sprite sheet](expressions.png) contains four 80 x 80 cells,
left to right: curious, in flight, smiling and winking. The sheet is a
design asset, not a fifth upload.

| Scene | Loop | Still | Matador picture key setting |
| --- | --- | --- | --- |
| [Suspended stairs](help.gif) | 5 s, eyes follow the light up the steps | [PNG](help.png) | `MATADOR_HELP_PICTURE` |
| [Endless corridor](ping.gif) | 3.2 s, flight through the corridor | [PNG](ping.png) | `MATADOR_PING_PICTURE` |
| [Flooded arcade](welcome.gif) | 4 s, a hop and a smaller bounce | [PNG](welcome.png) | `MATADOR_WELCOME_PICTURE` |
| [Moonlit crossing](goodbye.gif) | 7 s, a slow drift and a wink | [PNG](goodbye.png) | `MATADOR_GOODBYE_PICTURE` |
| [Crossroads](setup.gif) | 5.6 s, looking between sun and moon | [PNG](setup.png) | `MATADOR_SETUP_PICTURE` |
| [Tea break](tea.gif) | 5.04 s, a smile in a teacup | [PNG](tea.png) | `MATADOR_TEA_PICTURE` |
| [Home](home.gif) | 6.72 s, a wink by the water | [PNG](home.png) | `MATADOR_HOME_PICTURE` |
| [Observatory](settings.gif) | 5.6 s, tracking the night sky | [PNG](settings.png) | `MATADOR_SETTINGS_PICTURE` |
| [Cable car](channel.gif) | 6.72 s, crossing the valley | [PNG](channel.png) | `MATADOR_CHANNEL_PICTURE` |
| [Lighthouse](tools.gif) | 5.88 s, a wink in the beam | [PNG](tools.png) | `MATADOR_TOOLS_PICTURE` |
| [Moonlit letter](ticket.gif) | 5.6 s, a letter floating on the lake | [PNG](ticket.png) | `MATADOR_TICKET_PICTURE` |
| [Three doors](roles.gif) | 5.76 s, choosing a path | [PNG](roles.png) | `MATADOR_ROLES_PICTURE` |
| [Night watch](moderation.gif) | 5.76 s, crossing a guarded bridge | [PNG](moderation.png) | `MATADOR_MODERATION_PICTURE` |
| [Library](faq.gif) | 5.76 s, reading under the stars | [PNG](faq.png) | `MATADOR_FAQ_PICTURE` |
| [Archive](backup.gif) | 5.76 s, a skyline of moving drawers | [PNG](backup.png) | `MATADOR_BACKUP_PICTURE` |
| [Arrival](arrival.gif) | 5.76 s, a light on the porch | [PNG](arrival.png) | `MATADOR_ARRIVAL_PICTURE` |
| [Guard](guard.gif) | 5.76 s, the night guard at the gate | [PNG](guard.png) | `MATADOR_GUARD_PICTURE` |
| [Open gate](verified.gif) | 4.8 s, a wave through the open gate | [PNG](verified.png) | `MATADOR_VERIFIED_PICTURE` |
| [Unfolded letter](ticket-open.gif) | 4.8 s, peeking over a new letter | [PNG](ticket-open.png) | `MATADOR_TICKET_OPEN_PICTURE` |
| [Night desk](ticket-desk.gif) | 4.8 s, writing under the lamp | [PNG](ticket-desk.png) | `MATADOR_TICKET_DESK_PICTURE` |
| [Sealed letter](ticket-closed.gif) | 4.8 s, resting by the lake | [PNG](ticket-closed.png) | `MATADOR_TICKET_CLOSED_PICTURE` |
| [Filing shelves](ticket-archive.gif) | 4.8 s, one drawer open | [PNG](ticket-archive.png) | `MATADOR_TICKET_ARCHIVE_PICTURE` |

Each PNG matches the first frame of its GIF. For a still card, upload
the PNG with `--upload-image` and use the returned key for that scene.
Run `python assets/brand/setup_scenes.py` for Crossroads, Tea break and Home.
Run `python assets/brand/stations.py` for Observatory, Cable car and Lighthouse.
Run `python assets/brand/mail.py` to render the support panel illustration.
Run `python assets/brand/nightshift.py` for the roles, moderation, FAQ and archive scenes, the
[6 s avatar](avatar.gif) and the [8 s profile banner](moonrise.gif).
Run `python assets/brand/arrival.py` for Arrival and Guard.
Run `python assets/brand/desk_scenes.py` for Open gate, Unfolded letter, Night desk, Sealed letter and Filing shelves.
The bot embeds all twenty-two card GIFs. Verification codes are separate PNGs generated at runtime.
The two profile loops are separate uploads, never installed by `--upload-art`.

Run `python assets/brand/icons.py` after exporting the sprite sheet. It
produces fifteen 128 x 128 transparent server emoji and the 960 x 486
[preview strip](icons.png). `--upload-art` caches this strip separately
as `.quesadilla-art/MATADOR_ICONS_PICTURE_V3`. The environment override
is still `MATADOR_ICONS_PICTURE`. Only **Install icons** or **Save & add
icons** uploads individual emoji.

The `role-icons/` folder contains optional 128 x 128 transparent role badge
sources and PNG renders for Member, Developer, Staff and Bots. They are
community artwork only: `--upload-art` does not install them automatically.

Keep all text in the native card. Supply existing keys, not paths or URLs.
See [greetings](../../docs/greetings.md) for the fallback behavior.
