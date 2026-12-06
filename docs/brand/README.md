# Telpora brand assets

The Telpora logo — "Expose": a local server rising above the surface line
into the open. The lime dome above the bar is the server now public; the
dark core is the machine itself; the faded arc below the bar is its hidden
local half. Use these files as the single source of truth for the logo
everywhere — do not redraw it.

## Files

| File | Use |
| --- | --- |
| `telpora-mark-dark.svg` | Primary mark for dark backgrounds, transparent |
| `telpora-mark-light.svg` | Primary mark for light backgrounds, transparent |
| `telpora-mark-mono-white.svg` | Single-color white version (menu-bar template, watermarks); the core is knocked out |
| `telpora-mark-mono-black.svg` | Single-color black version (menu-bar template, print); the core is knocked out |
| `telpora-icon-dark.svg` | App icon tile, dark (`#101010` rounded square + mark). Built on Apple's macOS icon grid (Apple Design Resources template): on a 1024 canvas the tile is **824×824** (100px transparent margin, corner radius ~185) and the mark sits in the 600×600 primary content zone. Never draw the tile edge-to-edge or at 90% — the icon will look bigger than every other app in the Dock. Icon set rules (Tauri v2 docs, "App Icons"): PNGs square RGBA — `32x32.png`, `128x128.png`, `128x128@2x.png` (256), `icon.png` (512); `icon.ico` layers exactly 16, 24, 32, 48, 64, 256; `icon.icns` carries the full Apple iconset (16, 32, 64, 128, 256, 512, 1024 incl. @2x). The menu-bar tray icon is a separate template image: black + alpha only, set with `icon_templated` on macOS in `src-tauri/src/tray.rs` |
| `telpora-icon-light.svg` | App icon tile, light (`#f9f9f9` rounded square + mark) |
| `telpora-mark-dark-1024.png` / `telpora-mark-light-1024.png` | Raster mark, 1024px, transparent |
| `telpora-icon-dark-1024.png` / `telpora-icon-light-1024.png` | Raster app icon, 1024px |
| `lockup-on-dark.png` / `lockup-on-light.png` | Horizontal lockup: mark + "telpora" wordmark (Inter SemiBold, lowercase) |
| `favicon.ico` | Favicon (16/32/48) built from the dark app icon |

## Colors (from `packages/ui/src/styles/tokens.css`)

- Brand lime (the dome): `hsl(82 64% 72%)` = `#c4e58a` — the only accent color
- Dark surface: `#101010`; light surface: `#f9f9f9`
- Bar and ghost arc on dark: `#f4f4f2`; on light: `#18181b`
- The core is `#101010` in the color versions, knocked out (transparent) in
  the mono versions. The ghost arc is always the foreground color at 38%
  opacity.

## Lockup construction (standard)

Unit `x` = the x-height of the wordmark (Inter SemiBold "telpora").

- Symbol height (bounding box) = ascender height of the wordmark (top of
  "l" to baseline) = 1.29x. The symbol's top aligns with the ascender
  line, its bottom with the baseline; the "p" descender drops below
  naturally. Never center the symbol against the wordmark block.
- Gap between symbol and wordmark = 0.5x.
- Clear space around the lockup = 1x on all sides.
- Wordmark: Inter SemiBold, all lowercase, default letter spacing.

## Rules

- Never recolor the mark outside the palette above; never add gradients,
  shadows, or outlines.
- Keep clear space around the mark of at least the dome's radius on all
  sides.
- For single-color contexts (macOS menu-bar template icons), use the mono
  versions.

## Where the logo already lives in the codebase

- In-app mark: the `TelporaMark` component in
  `packages/ui/src/components/ui/app-shell.tsx` uses the **compact
  small-size variant** of the mark (bigger dome, thicker bar, no ghost
  arc — the ghost turns to mush under ~32px), wide slot (`h-6 w-11`,
  viewBox `0 12 64 36`), dome in `var(--brand-accent)` with the core
  knocked out via `fillRule="evenodd"`, bar in `currentColor`. It renders
  in the sidebar header and titlebar of every app that uses `AppShell`.
  Use the full mark (with ghost arc) only at large sizes: app icons,
  lockups, marketing.
- Desktop bundle icons: `apps/desktop/src-tauri/icons/`
  (`icon.png`, `icon.icns`, `icon.ico`, `128x128.png`, `32x32.png`,
  `tray-icon.png`) — generated from `telpora-icon-dark.svg` and the
  mono-black mark. If the mark changes, regenerate that set from the files
  here.
