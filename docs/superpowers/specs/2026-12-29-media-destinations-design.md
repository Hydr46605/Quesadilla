# Private 2.3.0: artwork and destinations

Keep `/config` in its original server, channel and person session. Select a
destination from the same server's current text channels, then confirm in
the preview. A saved remote destination must not move merely because the
editor is open elsewhere. Check the choice again at save time. Keep the
current channel usable even when channel metadata is missing.

Use `picture`, not `files`, on interaction cards. Explicitly upload bundled
art once with the bot, saving only media names locally. Never upload at
startup. Allow a custom picture on each greeting and on announcement drafts;
accept Matador media names or canonical media links, never fetch user URLs.
Keep the plain style and the no-picture option.

Owner mode requires both a current interaction administrator bit and matching
owner metadata in the same server. Explicit admin lists remain independent.
Test with synthetic interactions, changed access, disappearing channels,
storage migrations, preview/delivery equality and loopback uploads. Do not
change real media or commands without separate approval.
