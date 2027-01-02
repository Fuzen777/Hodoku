---
type: Design Reference
title: DESIGN
---

# Hodoku Design Reference

Inherits the workspace's shared [DESIGN](../../DESIGN.md). Where this file differs, this file wins.

## App Declarations

| Declaration | Choice |
| --- | --- |
| Signature color | Violet (`#5b50d6` Fill, `#aaa3ff` Text), shared with Karakuri |
| List density | Compact, so that Browse shows more files at once |
| Icon set | Lucide |
| Touch support | No |
| Themes | Dark and Light (follows Windows, with title-bar switcher) |
| Deviations | None |

## App Icon

- **Concept**: Unfolded furoshiki cloth with rising arrow ("Cloth open, contents rising").
- **Tile**: Shared `1024 × 1024` canvas, `64` inset (`896 × 896` rounded rectangle, `rx="200"`), `#111111` fill, `#404040` outline (`stroke-width="12"`).
- **Glyph**: Monochrome `#aaa3ff` (Signature Text) line artwork with `stroke-width="62"` (optically thickened at `32 px` → `68`, `24 px` → `74`, and `16 px` → `86`).
- **Source & Assets**: Regenerate via `node Scripts/Generate-Icons.mjs`.
