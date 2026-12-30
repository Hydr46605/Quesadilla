# Quesadilla site

Run from the repository root with Node 24 LTS and pnpm 11:

```sh
pnpm --dir site install --frozen-lockfile
pnpm --dir site dev
pnpm --dir site check
pnpm --dir site build
pnpm --dir site preview
```

The [Pages workflow](../.github/workflows/site.yml) builds with
`SITE_BASE=/Quesadilla/` for <https://hydr46605.github.io/Quesadilla/>.
Pull requests check and build the site without deploying. Pushes to `main`
that change the site, artwork, Cargo manifest, Rust utility handler or the
workflow deploy only `site/dist/`. Select **GitHub Actions** as the Pages
source. A manual workflow run on `main` can redeploy the site without a bot release.

To reproduce the subdirectory locally, set `SITE_BASE=/Quesadilla/` for both
`build` and `preview`. No login, credentials, database or Rust compiler required.
The die rolls locally. The invitation goes directly to Matador and requests
basic messaging permissions, not role or moderation privileges.

## Art direction

The staircase leads from the cursor in the Q to the command that draws it.
The arcade uses ink (`#100e12`), warm paper (`#fff8ef`) and the darkest stop
of the supplied Matador logo (`#e1115e`) for installation. The brighter red
marks actions and light from the portal. Keep the eyes on the character grid
and preserve the original wordmark at rest. The cursor hops to the dot of the
i on focus or hover. Reduced motion skips the jump and the die's rotation.

`Arcade.astro` extracts just the `die` handler from `src/app/utility.rs` at
build time. `arcade.ts` samples the moving shape on a fixed grid, then
typesets the Rust source in horizontal rows using a cached glyph atlas.
`python assets/brand/portal.py` regenerates the background using the brand
tools documented in [EXPORTS.md](../assets/brand/EXPORTS.md).
See the [artwork notice](../assets/brand/NOTICE.md). The supplied transparent
Matador mark identifies the invitation destination.

## Updating the catalog

Compare `src/commands.ts` with the public command set when it changes. The
offline `cargo run --locked -- --commands` also includes optional commands
if enabled locally. The feature list and homepage count use the same entries.
Check both languages and examples. Do not run `--register` for website changes.
